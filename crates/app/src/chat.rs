use std::{env, fs, io, path::PathBuf, rc::Rc};

use gpui_kit::component::{
    Theme,
    input::{InputEvent, TextareaState},
    message_scroller::MessageScrollerState,
};
use gpui_kit::*;
use numo_core::{
    claude_code::{self, Account, Event, Session},
    tools::Workspace,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Ask,
    Reply,
    Step,
}

#[derive(Clone)]
pub struct Line {
    pub id: usize,
    pub kind: Kind,
    pub text: SharedString,
}

pub enum Start {
    Fresh,
    Folder(PathBuf),
    Trial,
}

pub enum Stage {
    Checking,
    NoClaudeCode,
    SignedOut,
    SigningIn,
    PickFolder,
    Ready,
}

pub struct Chat {
    pub stage: Stage,
    pub problem: Option<SharedString>,
    pub working: bool,
    pub lines: Rc<Vec<Line>>,
    pub scroller: Entity<MessageScrollerState>,
    pub composer: Entity<TextareaState>,
    folder: Option<PathBuf>,
    session: Option<Session>,
    // Dropping this stops an old session's events from arriving.
    _events: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl Chat {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Ask what's in this folder")
        });
        let subscriptions = [
            cx.observe(&scroller, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            cx.subscribe_in(&composer, window, |chat, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    chat.send(window, cx);
                }
            }),
        ];
        let mut chat = Self {
            stage: Stage::Checking,
            problem: None,
            working: false,
            lines: Rc::default(),
            scroller,
            composer,
            folder: None,
            session: None,
            _events: None,
            _subscriptions: subscriptions,
        };
        match start {
            Start::Fresh => chat.check_account(window, cx),
            Start::Folder(folder) => {
                chat.folder = Some(folder);
                chat.check_account(window, cx);
            }
            Start::Trial => chat.start_trial(cx),
        }
        chat
    }

    pub fn check_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Checking;
        cx.notify();
        let account = cx.background_spawn(async { claude_code::account() });
        cx.spawn_in(window, async move |chat, cx| {
            let account = account.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.stage = match account {
                    Account::NotInstalled => Stage::NoClaudeCode,
                    Account::SignedOut => Stage::SignedOut,
                    Account::SignedIn => Stage::PickFolder,
                };
                if let (Stage::PickFolder, Some(folder)) = (&chat.stage, chat.folder.clone()) {
                    chat.open_folder(folder, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::SigningIn;
        self.problem = None;
        cx.notify();
        let sign_in = cx.background_spawn(async { claude_code::sign_in() });
        cx.spawn_in(window, async move |chat, cx| {
            let result = sign_in.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.problem = result.err().map(|error| error.to_string().into());
                chat.check_account(window, cx);
            });
        })
        .detach();
    }

    pub fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose folder".into()),
        });
        cx.spawn_in(window, async move |chat, cx| {
            let Ok(Ok(Some(mut folders))) = picked.await else { return };
            let Some(folder) = folders.pop() else { return };
            _ = chat.update_in(cx, |chat, window, cx| chat.open_folder(folder, window, cx));
        })
        .detach();
    }

    fn open_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let folder = match Workspace::open(&folder) {
            Ok(workspace) => workspace.root().to_path_buf(),
            Err(error) => {
                self.folder = None;
                return self.fail(format!("Can't open {}: {error}", folder.display()), cx);
            }
        };
        self.push(Kind::Step, format!("Opened {}", folder.display()), cx);
        self.folder = Some(folder);
        self.problem = None;
        self.stage = Stage::Ready;
        self.connect(cx);
        self.composer.update(cx, |composer, cx| composer.focus(window, cx));
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = &self.folder else { return };
        let (sender, events) = async_channel::unbounded();
        let session = env::current_exe().and_then(|numo| {
            Session::start(&numo, &home()?, folder, move |event| _ = sender.try_send(event))
        });
        match session {
            Ok(session) => self.session = Some(session),
            Err(error) => return self.fail(error.to_string(), cx),
        }
        self._events = Some(cx.spawn(async move |chat, cx| {
            while let Ok(event) = events.recv().await {
                if chat.update(cx, |chat, cx| chat.on_event(event, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Text(text) => self.stream(&text, cx),
            Event::ToolStarted(tool) => self.push(Kind::Step, step(&tool), cx),
            Event::TurnDone => self.finish(cx),
            Event::TurnFailed(reason) => self.fail(reason, cx),
            Event::Closed(reason) => {
                self.session = None;
                self.fail(reason, cx);
            }
        }
    }

    pub fn finish(&mut self, cx: &mut Context<Self>) {
        self.working = false;
        cx.notify();
    }

    fn fail(&mut self, reason: String, cx: &mut Context<Self>) {
        self.problem = Some(reason.into());
        self.finish(cx);
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_owned();
        if text.is_empty() || self.working {
            return;
        }
        // A restarted session has no memory of the chat until job records exist.
        if self.session.is_none() {
            self.connect(cx);
        }
        let Some(session) = &mut self.session else { return };
        if let Err(error) = session.send(&text) {
            self.session = None;
            return self.fail(format!("Couldn't reach Claude Code: {error}"), cx);
        }
        self.problem = None;
        self.working = true;
        self.push(Kind::Ask, text, cx);
        self.composer.update(cx, |composer, cx| composer.set_value("", window, cx));
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    pub fn push(&mut self, kind: Kind, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let lines = Rc::make_mut(&mut self.lines);
        lines.push(Line { id: lines.len(), kind, text: text.into() });
        self.scroller.update(cx, |scroller, cx| _ = scroller.append(1, cx));
        cx.notify();
    }

    pub fn stream(&mut self, text: &str, cx: &mut Context<Self>) {
        match Rc::make_mut(&mut self.lines).last_mut() {
            Some(line) if line.kind == Kind::Reply => {
                line.text = format!("{}{text}", line.text).into();
                let end = self.lines.len();
                self.scroller
                    .update(cx, |scroller, cx| _ = scroller.remeasure_items(end - 1..end, cx));
                cx.notify();
            }
            _ => self.push(Kind::Reply, text.to_owned(), cx),
        }
    }
}

fn step(tool: &str) -> String {
    match tool {
        "list_folder" => "Looked in the folder".into(),
        other => format!("Used {other}"),
    }
}

// Kept apart from the user's files, so Claude Code never loads instructions from them.
fn home() -> io::Result<PathBuf> {
    let home = env::home_dir().ok_or_else(|| io::Error::other("Can't find your home folder."))?;
    let folder = home.join("Library/Application Support/Numo");
    fs::create_dir_all(&folder)?;
    Ok(folder)
}
