use std::{collections::HashMap, env, fs, io, path::PathBuf, sync::Arc};

use gpui_kit::component::{
    Theme,
    input::{InputEvent, InputState, TextareaState},
    message_scroller::MessageScrollerState,
};
use gpui_kit::*;
use numo_core::{
    Answer, Folder, Job, JobInfo, Line, Places, Record, Update,
    claude_code::{self, Account},
};

use crate::{NewJob, Stop, UseKey, UsePlan};

// The name of Numo's entry in the Mac's keychain.
const KEY: &str = "numo-anthropic-api-key";

pub enum Start {
    Fresh,
    Folder(PathBuf),
    Trial,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Ready,
    NoClaudeCode,
    SignedOut,
    SigningIn,
    EnterKey,
}

pub struct OpenJob {
    // Only a made-up trial job has none.
    pub job: Option<Job>,
    pub info: JobInfo,
    pub lines: Vec<Line>,
    pub working: bool,
    pub problem: Option<SharedString>,
    pub _updates: Task<()>,
}

pub struct Chat {
    pub stage: Stage,
    pub problem: Option<SharedString>,
    pub jobs: Vec<JobInfo>,
    pub open: HashMap<i64, OpenJob>,
    pub current: Option<i64>,
    pub scroller: Entity<MessageScrollerState>,
    pub composer: Entity<TextareaState>,
    pub key: Entity<InputState>,
    pub focus: FocusHandle,
    api_key: Option<String>,
    record: Option<Arc<Record>>,
    _subscriptions: [Subscription; 4],
}

impl OpenJob {
    // The card waiting for an answer, if there is one.
    pub fn asking(&self) -> Option<usize> {
        self.lines.iter().rposition(|line| matches!(line, Line::Card { answer: None, .. }))
    }
}

impl Chat {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("What should Numo do here?")
        });
        let key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("sk-ant-…"));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions =
            [
                cx.observe(&scroller, |_, _, cx| cx.notify()),
                cx.observe_window_appearance(window, |_, window, cx| {
                    Theme::sync_system_appearance(Some(window), cx);
                }),
                cx.subscribe_in(&composer, window, |chat, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => chat.send(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.on_app_quit(|chat, _| {
                    chat.open.clear();
                    async {}
                }),
            ];
        let mut chat = Self {
            stage: Stage::Ready,
            problem: None,
            jobs: Vec::new(),
            open: HashMap::new(),
            current: None,
            scroller,
            composer,
            key,
            focus,
            api_key: None,
            record: None,
            _subscriptions: subscriptions,
        };
        if let Start::Trial = start {
            chat.start_trial(cx);
            return chat;
        }
        match home().and_then(|home| {
            let record = Record::open(&home.join("numo.db")).map_err(io::Error::other)?;
            Ok((record.jobs().map_err(io::Error::other)?, record))
        }) {
            Ok((jobs, record)) => (chat.jobs, chat.record) = (jobs, Some(Arc::new(record))),
            Err(error) => chat.problem = Some(format!("Can't open your jobs: {error}").into()),
        }
        if let Start::Folder(folder) = start {
            chat.start_job(folder, window, cx);
        }
        let saved = cx.read_credentials(KEY);
        cx.spawn_in(window, async move |chat, cx| {
            let saved = saved.await.ok().flatten();
            let key = saved.and_then(|(_, key)| String::from_utf8(key).ok());
            _ = chat.update_in(cx, |chat, window, cx| match key {
                Some(_) => chat.connect_with(key, window, cx),
                None => chat.check_account(window, cx),
            });
        })
        .detach();
        chat
    }

    pub fn current(&self) -> Option<&OpenJob> {
        self.open.get(&self.current?)
    }

    pub fn check_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_key = self.api_key.is_some();
        let account = cx.background_spawn(async move {
            match claude_code::find() {
                Ok(_) if has_key => Account::SignedIn,
                _ => claude_code::account(),
            }
        });
        cx.spawn_in(window, async move |chat, cx| {
            let account = account.await;
            _ = chat.update(cx, |chat, cx| {
                chat.stage = match account {
                    Account::NotInstalled => Stage::NoClaudeCode,
                    Account::SignedOut => Stage::SignedOut,
                    Account::SignedIn => Stage::Ready,
                };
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

    // Open jobs hold the old connection, so they're opened again.
    fn connect_with(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.api_key = key;
        self.open.clear();
        if let Some(id) = self.current {
            self.open_job(id, window, cx);
        }
        self.check_account(window, cx);
    }

    pub fn enter_key(&mut self, _: &UseKey, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::EnterKey;
        self.problem = None;
        self.key.update(cx, |key, cx| key.focus(window, cx));
        cx.notify();
    }

    pub fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value(cx).trim().to_owned();
        if key.is_empty() {
            return;
        }
        let saved = cx.write_credentials(KEY, "api-key", key.as_bytes());
        cx.spawn_in(window, async move |chat, cx| {
            let saved = saved.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                if let Err(error) = saved {
                    chat.problem = Some(format!("Couldn't save the key: {error}").into());
                    return cx.notify();
                }
                chat.key.update(cx, |input, cx| input.set_value("", window, cx));
                chat.connect_with(Some(key), window, cx);
            });
        })
        .detach();
    }

    pub fn use_plan(&mut self, _: &UsePlan, window: &mut Window, cx: &mut Context<Self>) {
        // Already on the plan, so they want to sign in again.
        if self.api_key.is_none() {
            return self.sign_in(window, cx);
        }
        let deleted = cx.delete_credentials(KEY);
        cx.spawn_in(window, async move |chat, cx| {
            let deleted = deleted.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.connect_with(None, window, cx);
                let failed = |error| format!("Couldn't remove the saved key: {error}").into();
                chat.problem = deleted.err().map(failed);
            });
        })
        .detach();
    }

    pub fn new_job(&mut self, _: &NewJob, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose folder".into()),
        });
        cx.spawn_in(window, async move |chat, cx| {
            let Ok(Ok(Some(mut folders))) = picked.await else { return };
            let Some(folder) = folders.pop() else { return };
            _ = chat.update_in(cx, |chat, window, cx| chat.start_job(folder, window, cx));
        })
        .detach();
    }

    fn start_job(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = self.record.clone() else { return };
        let made = Folder::open(&folder).and_then(|folder| {
            let id = record.create(folder.root()).map_err(io::Error::other)?;
            record.job(id).map_err(io::Error::other)
        });
        match made {
            Ok(info) => {
                let id = info.id;
                self.jobs.insert(0, info);
                self.open_job(id, window, cx);
            }
            Err(error) => {
                self.problem = Some(format!("Can't use {}: {error}.", folder.display()).into());
                cx.notify();
            }
        }
    }

    pub fn open_job(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        if !self.open.contains_key(&id) {
            match self.load(id, cx) {
                Ok(open) => _ = self.open.insert(id, open),
                Err(error) => {
                    self.problem = Some(format!("Can't open this job: {error}.").into());
                    return cx.notify();
                }
            }
        }
        self.current = Some(id);
        let count = self.open[&id].lines.len();
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
        self.composer.update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }

    fn load(&self, id: i64, cx: &mut Context<Self>) -> io::Result<OpenJob> {
        let record = self.record.clone().ok_or_else(|| io::Error::other("no records"))?;
        let places = Places {
            home: home()?,
            numo: env::current_exe()?,
            claude: claude_code::find()?,
            api_key: self.api_key.clone(),
        };
        let (sender, updates) = async_channel::unbounded();
        let job = Job::open(record, id, places, move |update| _ = sender.try_send(update))?;
        let listen = cx.spawn(async move |chat, cx| {
            while let Ok(update) = updates.recv().await {
                if chat.update(cx, |chat, cx| chat.on_update(id, update, cx)).is_err() {
                    break;
                }
            }
        });
        Ok(OpenJob {
            info: job.info(),
            lines: job.lines(),
            job: Some(job),
            working: false,
            problem: None,
            _updates: listen,
        })
    }

    pub fn on_update(&mut self, id: i64, update: Update, cx: &mut Context<Self>) {
        let Some(open) = self.open.get_mut(&id) else { return };
        let showing = self.current == Some(id);
        match update {
            Update::Added(line) => {
                open.lines.push(line);
                if showing {
                    self.scroller.update(cx, |scroller, cx| _ = scroller.append(1, cx));
                }
            }
            Update::Changed(index, line) => {
                open.lines[index] = line;
                if showing {
                    self.scroller.update(cx, |scroller, cx| {
                        _ = scroller.remeasure_items(index..index + 1, cx);
                    });
                }
            }
            Update::Job(info) => {
                // The job that just moved on goes to the top of the list.
                self.jobs.retain(|job| job.id != id);
                self.jobs.insert(0, info.clone());
                open.info = info;
            }
            Update::Working(working) => open.working = working,
            Update::Problem(problem) => open.problem = Some(problem.into()),
        }
        cx.notify();
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_owned();
        if !text.is_empty() && self.say(&text, cx) {
            self.composer.update(cx, |composer, cx| composer.set_value("", window, cx));
        }
    }

    pub fn say(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.current.and_then(|id| self.open.get_mut(&id)) else { return false };
        let Some(job) = &open.job else { return false };
        let sent = job.send(text);
        open.problem = sent.as_ref().err().map(|error| error.to_string().into());
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        cx.notify();
        sent.is_ok()
    }

    pub fn answer(&mut self, index: usize, answer: Answer) {
        if let Some(job) = self.current().and_then(|open| open.job.as_ref()) {
            job.answer(index, answer);
        }
    }

    pub fn undo(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(open) = self.current.and_then(|id| self.open.get_mut(&id)) else { return };
        let Some(job) = &open.job else { return };
        open.problem = job.undo(index).err().map(|error| format!("Can't undo: {error}.").into());
        cx.notify();
    }

    pub fn stop(&mut self, _: &Stop, _: &mut Window, _: &mut Context<Self>) {
        if let Some(job) = self.current().and_then(|open| open.job.as_ref()) {
            job.stop();
        }
    }

    pub fn set_ask_first(&mut self, ask_first: bool) {
        if let Some(job) = self.current().and_then(|open| open.job.as_ref()) {
            job.set_ask_first(ask_first);
        }
    }

    pub fn forget(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let sure = window.prompt(
            PromptLevel::Warning,
            "Forget this job?",
            Some("The chat goes, and its changes can't be undone any more. Your files stay as they are."),
            &["Forget", "Cancel"],
            cx,
        );
        cx.spawn(async move |chat, cx| {
            if sure.await != Ok(0) {
                return;
            }
            _ = chat.update(cx, |chat, cx| {
                // Closing it first stops any work still going on.
                chat.open.remove(&id);
                let forgotten = chat.record.as_ref().map(|record| record.forget(id));
                if let Some(Err(error)) = forgotten {
                    chat.problem = Some(format!("Couldn't forget this job: {error}").into());
                } else {
                    chat.jobs.retain(|job| job.id != id);
                    _ = home().map(|home| fs::remove_dir_all(home.join(format!("backups/{id}"))));
                }
                if chat.current == Some(id) {
                    chat.current = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// Kept apart from the user's files, so Claude Code never loads instructions from them.
fn home() -> io::Result<PathBuf> {
    let usual = || Some(env::home_dir()?.join("Library/Application Support/Numo"));
    let folder = env::var_os("NUMO_HOME").map(PathBuf::from).or_else(usual);
    let folder = folder.ok_or_else(|| io::Error::other("Can't find your home folder."))?;
    fs::create_dir_all(&folder)?;
    Ok(folder)
}
