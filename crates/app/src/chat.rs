use std::{
    collections::HashMap,
    env, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui_kit::component::{
    Theme,
    input::{InputEvent, InputState, TextareaState},
    message_scroller::MessageScrollerState,
    select::{SearchableVec, SelectEvent, SelectState},
};
use gpui_kit::*;
use numo_core::{
    About, Answer, Bot, CHATGPT, CLAUDE, EFFORTS, Job, KINDS, Limit, Line, Look, MODELS, Memory,
    Places, Record, Route, Status, Update,
    claude_code::{self, Account, SignIn},
    codex, is_plain, new_key,
};

use crate::{
    AddFolder, NewBot, Stop, UseKey, UsePlan,
    account::Me,
    call::{Call, VOICE},
    face::{COLORS, SHAPES},
    keys::{self, Keys},
    library::Entry,
};

pub enum Start {
    Fresh,
    Folder(PathBuf),
    Trial,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Checking,
    Ready,
    NoClaudeCode,
    SignedOut,
    SigningIn,
    EnterKey,
}

pub struct OpenBot {
    // Only a made-up trial bot has none.
    pub job: Option<Job>,
    pub bot: Bot,
    pub lines: Vec<Line>,
    pub working: bool,
    pub problem: Option<SharedString>,
    // The message just sent, which slides up into place.
    pub fresh: Option<usize>,
    pub _updates: Task<()>,
}

// The form for a new bot, or for one the user is changing.
#[derive(Clone)]
pub struct Editing {
    pub id: Option<i64>,
    pub proposal: Option<usize>,
    pub look: Look,
    pub skills: Vec<String>,
    pub provider: &'static str,
    pub model: SharedString,
    pub effort: &'static str,
}

// A dropdown of names.
pub type Pick = SelectState<SearchableVec<SharedString>>;

pub struct Chat {
    pub stage: Stage,
    // False until a new user leaves the welcome screen.
    pub started: bool,
    pub problem: Option<SharedString>,
    pub bots: Vec<Bot>,
    // The main bot, which can bring in the others.
    pub lead: i64,
    pub open: HashMap<i64, OpenBot>,
    pub current: Option<i64>,
    pub editing: Option<Editing>,
    // The library of ready-made bots, open on one kind.
    pub library: Option<usize>,
    // The page about the user is open.
    pub account: bool,
    pub me: Me,
    pub find: Entity<InputState>,
    pub details: bool,
    pub scroller: Entity<MessageScrollerState>,
    pub composer: Entity<TextareaState>,
    pub key: Entity<InputState>,
    pub name: Entity<InputState>,
    pub role: Entity<TextareaState>,
    pub soul: Entity<TextareaState>,
    pub model: Entity<Pick>,
    pub effort: Entity<Pick>,
    // The AI each kind of helper task goes to, in the order of KINDS.
    pub routes: Vec<Entity<Pick>>,
    pub focus: FocusHandle,
    api_key: Option<String>,
    record: Option<Arc<Record>>,
    // Everything the bots keep between chats, newest first.
    pub memories: Vec<Memory>,
    // The memory being reworded, if any: which, the words, and who it's for.
    pub memory_edit: Option<(i64, Entity<InputState>, About)>,
    signing_in: Option<Task<()>>,
    pub chatgpt: Account,
    // Each provider's limits as last heard, Claude first.
    pub usage: Vec<(String, Vec<Limit>)>,
    // The models the user's ChatGPT plan offers, as ids and names.
    chatgpt_models: Vec<(SharedString, SharedString)>,
    chatgpt_signing_in: Option<Task<()>>,
    chatgpt_check: Option<Task<()>>,
    pub call: Option<Call>,
    // The user shrank the call to its small bar.
    pub call_small: bool,
    // The call that just ended, how long it ran, and the task that clears it away.
    pub ended: Option<(i64, u64, Task<()>)>,
    // The user's ElevenLabs key, which gives calls a natural voice.
    pub voice_key: Option<String>,
    // The secrets in the keychain, rewritten whole when one changes. None until they've been read,
    // so a save can never write over the database key with an empty entry.
    keys: Option<Keys>,
    pub voice_input: Entity<InputState>,
    pub voice_problem: Option<SharedString>,
    // The ElevenLabs voice calls use, and the ones the user's account offers as ids and names.
    pub voice: String,
    pub voices: Vec<(String, String)>,
    // The voice drum: scrolling not yet turned into a step, which way it last turned, and
    // the pause before the voice it stopped on says hello.
    pub turning: f32,
    pub turned: f32,
    pub _settle: Option<Task<()>>,
    _subscriptions: [Subscription; 10],
    _routes: Vec<Subscription>,
}

impl OpenBot {
    // The card waiting for an answer, if there is one.
    pub fn asking(&self) -> Option<usize> {
        self.lines
            .iter()
            .rposition(|line| matches!(line, Line::Card { card, answer: None } if card.waits()))
    }

    pub fn doing(&self) -> SharedString {
        let step = self.bot.plan.steps.iter().find(|step| step.status == Status::Doing);
        match (self.asking(), step) {
            (Some(_), _) => "Waiting for you".into(),
            (_, Some(step)) => step.title.clone().into(),
            _ => "Working on it".into(),
        }
    }
}

impl Chat {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("Message")
        });
        let key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("sk-ant-…"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Search bots"));
        let voice_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("ElevenLabs key"));
        let role = cx.new(|cx| {
            let role = TextareaState::new(window, cx).auto_grow(2, 4);
            role.placeholder("Such as: sort receipts by month")
        });
        let soul = cx.new(|cx| {
            let soul = TextareaState::new(window, cx).auto_grow(2, 4);
            soul.placeholder("How it talks. A SOUL.md works too.")
        });
        let pick = |list: &[(&'static str, &'static str)], window: &mut Window, cx: &mut App| {
            let names = list.iter().map(|(_, name)| SharedString::from(*name)).collect::<Vec<_>>();
            cx.new(|cx| SelectState::new(SearchableVec::new(names), None, window, cx))
        };
        let (model, effort) = (pick(&MODELS, window, cx), pick(&EFFORTS, window, cx));
        let routes: Vec<_> = KINDS.iter().map(|_| pick(&[], window, cx)).collect();
        let picked = routes.iter().enumerate().map(|(at, route)| {
            cx.subscribe(route, move |chat, _, SelectEvent::Confirm(name), cx| {
                let choices = chat.route_choices();
                let Some((route, _)) = choices.iter().find(|(_, n)| Some(n) == name.as_ref())
                else {
                    return;
                };
                if let Some(record) = &chat.record {
                    chat.problem = record
                        .set_route(KINDS[at].0, route.as_ref())
                        .err()
                        .map(|error| format!("Couldn't save that: {error}").into());
                }
                cx.notify();
            })
        });
        let picked: Vec<_> = picked.collect();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let subscriptions = [
            cx.observe(&scroller, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
            }),
            cx.subscribe_in(
                &composer,
                window,
                |chat, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { shift: false, .. } => chat.send(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.observe(&name, |_, _, cx| cx.notify()),
            cx.observe(&find, |_, _, cx| cx.notify()),
            cx.subscribe(&model, |chat, _, SelectEvent::Confirm(name), cx| {
                let Some(editing) = &chat.editing else { return };
                let models = chat.models(editing.provider, &editing.model);
                let id =
                    models.into_iter().find(|(_, n)| Some(n) == name.as_ref()).map(|(id, _)| id);
                if let (Some(editing), Some(id)) = (&mut chat.editing, id) {
                    editing.model = id;
                }
                cx.notify();
            }),
            cx.subscribe(&effort, |chat, _, SelectEvent::Confirm(name), cx| {
                let id =
                    EFFORTS.iter().find(|(_, n)| name.as_deref() == Some(*n)).map(|(id, _)| *id);
                if let (Some(editing), Some(id)) = (&mut chat.editing, id) {
                    editing.effort = id;
                }
                cx.notify();
            }),
            // Returning from installation or browser sign-in.
            cx.observe_window_activation(window, |chat, window, cx| {
                if !window.is_window_active() {
                    return;
                }
                if chat.stage == Stage::NoClaudeCode {
                    chat.check_account(window, cx);
                }
                // Numo's Codex only signs in through Numo, so there's nothing new to find otherwise.
                if chat.record.is_some()
                    && (chat.chatgpt == Account::NotInstalled || chat.chatgpt_signing_in())
                {
                    chat.check_chatgpt(window, cx);
                }
            }),
            cx.observe_window_bounds(window, |chat, window, cx| chat.fit(window, cx)),
            cx.on_app_quit(|chat, _| {
                chat.open.clear();
                async {}
            }),
        ];
        let mut chat = Self {
            stage: Stage::Checking,
            started: false,
            problem: None,
            bots: Vec::new(),
            lead: 0,
            open: HashMap::new(),
            current: None,
            editing: None,
            library: None,
            account: false,
            me: Me::default(),
            find,
            details: false,
            scroller,
            composer,
            key,
            name,
            role,
            soul,
            model,
            effort,
            routes,
            focus,
            api_key: None,
            record: None,
            memories: Vec::new(),
            memory_edit: None,
            signing_in: None,
            chatgpt: Account::SignedOut,
            usage: Vec::new(),
            chatgpt_models: Vec::new(),
            chatgpt_signing_in: None,
            chatgpt_check: None,
            call: None,
            call_small: false,
            ended: None,
            voice_key: None,
            keys: None,
            voice_input,
            voice_problem: None,
            voice: VOICE.into(),
            voices: Vec::new(),
            turning: 0.,
            turned: 0.,
            _settle: None,
            _subscriptions: subscriptions,
            _routes: picked,
        };
        chat.fit(window, cx);
        if let Start::Trial = start {
            chat.start_trial(cx);
            return chat;
        }
        let record = open_record(cx);
        crate::transcribe::warm_up();
        let me = cx.background_spawn(async { Me::from_mac() });
        cx.spawn(async move |chat, cx| {
            let me = me.await;
            _ = chat.update(cx, |chat, cx| {
                chat.me = me;
                cx.notify();
            });
        })
        .detach();
        // Anything left from a call when Numo last quit or crashed.
        crate::call::clear_voice();
        cx.spawn_in(window, async move |chat, cx| {
            let (record, keys) = match record.await {
                Ok((bots, record, keys)) => (Ok((bots, record)), keys),
                Err(error) => (Err(error), None),
            };
            let keys = keys.unwrap_or_default();
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.keys = keys.get("record").map(|_| keys.clone());
                chat.show(record, start, window, cx)
            });
            let key = keys.get("anthropic");
            if let Some(voice_key) = keys.get("voice_key") {
                _ = chat.update(cx, |chat, _| {
                    // Keys saved before voices could be picked were kept as "api-key".
                    if let Some(voice) = keys.get("voice").filter(|voice| voice != "api-key") {
                        chat.voice = voice;
                    }
                    chat.voice_key = Some(voice_key.clone());
                });
                let listed =
                    cx.background_spawn(async move { crate::call::voices(&voice_key) }).await;
                _ = chat.update(cx, |chat, cx| {
                    chat.voices = listed.unwrap_or_default();
                    cx.notify();
                });
            }
            _ = chat.update_in(cx, |chat, window, cx| match key {
                Some(_) => chat.connect_with(key, window, cx),
                None => chat.check_account(window, cx),
            });
            _ = chat.update_in(cx, |chat, window, cx| chat.check_chatgpt(window, cx));
        })
        .detach();
        chat
    }

    fn show(
        &mut self,
        record: Result<(Vec<Bot>, Record)>,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match record {
            Ok((bots, record)) => {
                // They come with the main bot first.
                self.lead = bots.first().map_or(0, |bot| bot.id);
                self.usage = record.usage().unwrap_or_default();
                (self.bots, self.record) = (bots, Some(Arc::new(record)));
                self.load_memories();
            }
            Err(error) => self.problem = Some(format!("Can't open your bots: {error}").into()),
        }
        self.started = self.bots.iter().any(|bot| !bot.latest.is_empty());
        if let Start::Folder(folder) = start {
            self.started = true;
            self.open_bot(self.lead, window, cx);
            self.use_folder(folder, cx);
        } else if self.started {
            self.open_bot(self.lead, window, cx);
        }
        cx.notify();
    }

    // A short window keeps the form on one page by scrolling long text inside its box.
    fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = if window.viewport_size().height < px(660.) { 2 } else { 4 };
        for text in [&self.role, &self.soul] {
            text.update(cx, |text, cx| text.set_auto_grow(2, rows, cx));
        }
    }

    pub fn current(&self) -> Option<&OpenBot> {
        self.open.get(&self.current?)
    }

    pub fn uses_key(&self) -> bool {
        self.api_key.is_some()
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
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.stage = match account {
                    Account::NotInstalled => Stage::NoClaudeCode,
                    Account::SignedOut => Stage::SignedOut,
                    Account::SignedIn => Stage::Ready,
                };
                if chat.stage != Stage::Ready {
                    chat.end_call(cx);
                }
                if chat.stage == Stage::Ready && chat.current.is_none() {
                    chat.open_bot(chat.lead, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::SigningIn;
        self.problem = None;
        self.end_call(cx);
        cx.notify();
        // Replacing or dropping this task also ends the sign-in it was waiting for.
        self.signing_in = Some(cx.spawn_in(window, async move |chat, cx| {
            let result = async {
                let mut sign_in = SignIn::start()?;
                while !sign_in.finished()? {
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                io::Result::Ok(())
            };
            let result = result.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.problem = result.err().map(|error| error.to_string().into());
                chat.check_account(window, cx);
            });
        }));
    }

    // Whether Numo's own Codex is signed in to ChatGPT, and which models that plan offers.
    pub fn check_chatgpt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(numo_home) = home() else { return };
        // A late signed-out result must never undo a newer sign-in.
        self.chatgpt_check = Some(cx.spawn_in(window, async move |chat, cx| {
            let home = codex::home(&numo_home);
            let Some(codex) = codex::find() else {
                _ = chat.update(cx, |chat, cx| {
                    chat.chatgpt = Account::NotInstalled;
                    cx.notify();
                });
                return;
            };
            loop {
                let (path, dir) = (codex.clone(), home.clone());
                let account = cx.background_spawn(async move { codex::account(&path, &dir) }).await;
                let waiting = chat.update(cx, |chat, cx| {
                    chat.chatgpt = account;
                    if account == Account::SignedIn {
                        chat.chatgpt_signing_in = None;
                    }
                    cx.notify();
                    chat.chatgpt_signing_in()
                });
                if account == Account::SignedIn {
                    break;
                }
                if !matches!(waiting, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
            let models = {
                let (path, dir) = (codex.clone(), home.clone());
                cx.background_spawn(async move { codex::models(&path, &dir) }).await
            };
            if let Ok(models) = models {
                _ = chat.update_in(cx, |chat, window, cx| {
                    chat.chatgpt_models =
                        models.into_iter().map(|(id, name)| (id.into(), name.into())).collect();
                    chat.fill_models(window, cx);
                    chat.fill_routes(window, cx);
                    cx.notify();
                });
            }
            let usage = cx.background_spawn(async move { codex::usage(&codex, &home) }).await;
            if let Ok(usage) = usage
                && !usage.is_empty()
            {
                _ = chat.update(cx, |chat, cx| {
                    if let Some(record) = &chat.record {
                        _ = record.save_usage(CHATGPT, &usage);
                    }
                    chat.set_usage(CHATGPT.into(), usage, cx);
                });
            }
        }));
    }

    fn set_usage(&mut self, provider: String, limits: Vec<Limit>, cx: &mut Context<Self>) {
        self.usage.retain(|(other, _)| *other != provider);
        self.usage.push((provider, limits));
        self.usage.sort_by_key(|(provider, _)| provider == CHATGPT);
        cx.notify();
    }

    pub fn sign_in_chatgpt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(codex), Ok(numo_home)) = (codex::find(), home()) else {
            return self.check_chatgpt(window, cx);
        };
        self.problem = None;
        // Replacing or dropping this task also ends the sign-in it was waiting for.
        self.chatgpt_signing_in = Some(cx.spawn_in(window, async move |chat, cx| {
            let result = async {
                let home = codex::home(&numo_home);
                let start = cx.background_spawn(async move { codex::SignIn::start(&codex, &home) });
                let mut sign_in = start.await?;
                while !sign_in.finished()? {
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                io::Result::Ok(())
            };
            let result = result.await;
            // Codex can report success just before a new session sees the account.
            if result.is_ok() {
                _ = chat.update_in(cx, |chat, window, cx| chat.check_chatgpt(window, cx));
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
            _ = chat.update_in(cx, |chat, window, cx| {
                chat.chatgpt_signing_in = None;
                let failed =
                    result.err().map(|error| format!("Couldn't sign in to ChatGPT: {error}"));
                chat.problem = failed.map(Into::into);
                chat.check_chatgpt(window, cx);
            });
        }));
        self.check_chatgpt(window, cx);
        cx.notify();
    }

    pub fn chatgpt_signing_in(&self) -> bool {
        self.chatgpt_signing_in.is_some()
    }

    pub fn cancel_chatgpt_sign_in(&mut self, cx: &mut Context<Self>) {
        self.chatgpt_signing_in = None;
        self.chatgpt_check = None;
        cx.notify();
    }

    // What a provider offers, Default first. A saved model it no longer lists still shows.
    pub fn models(&self, provider: &str, saved: &str) -> Vec<(SharedString, SharedString)> {
        let mut models: Vec<(SharedString, SharedString)> = match provider {
            CHATGPT => [("".into(), "Default".into())]
                .into_iter()
                .chain(self.chatgpt_models.iter().cloned())
                .collect(),
            _ => MODELS.iter().map(|(id, name)| ((*id).into(), (*name).into())).collect(),
        };
        if !models.iter().any(|(id, _)| id == saved) {
            models.push((saved.to_owned().into(), saved.to_owned().into()));
        }
        models
    }

    // What a kind of helper task can go to: the asking bot's own AI, or a model of either AI.
    pub fn route_choices(&self) -> Vec<(Option<Route>, SharedString)> {
        let route = |provider: &str, model: &str| Route {
            provider: provider.into(),
            model: model.into(),
            effort: String::new(),
        };
        let claude = MODELS.iter().filter(|(id, _)| !id.is_empty());
        let claude =
            claude.map(|(id, name)| (Some(route(CLAUDE, id)), format!("Claude {name}").into()));
        let chatgpt =
            [("".into(), "".into())].into_iter().chain(self.chatgpt_models.iter().cloned());
        let chatgpt = chatgpt.filter(|_| self.chatgpt != Account::NotInstalled).map(
            |(id, name): (SharedString, SharedString)| {
                let label =
                    if id.is_empty() { "ChatGPT".into() } else { format!("ChatGPT {name}") };
                (Some(route(CHATGPT, &id)), label.into())
            },
        );
        [(None, "Same as the asking bot".into())].into_iter().chain(claude).chain(chatgpt).collect()
    }

    // Shows each kind's saved choice. One that's no longer offered still shows, as it is.
    fn fill_routes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut choices = self.route_choices();
        let saved =
            |kind| self.record.as_ref().and_then(|record| record.route(kind).ok().flatten());
        let saved: Vec<_> = KINDS.iter().map(|(kind, _)| saved(kind)).collect();
        for route in saved.iter().flatten() {
            if !choices.iter().any(|(offered, _)| offered.as_ref() == Some(route)) {
                let label = format!(
                    "{} {}",
                    if route.provider == CHATGPT { "ChatGPT" } else { "Claude" },
                    route.model
                );
                choices.push((Some(route.clone()), label.into()));
            }
        }
        let names: Vec<_> = choices.iter().map(|(_, name)| name.clone()).collect();
        for (pick, saved) in self.routes.clone().iter().zip(saved) {
            let chosen =
                choices.iter().find(|(route, _)| *route == saved).map(|(_, name)| name.clone());
            pick.update(cx, |pick, cx| {
                pick.set_items(SearchableVec::new(names.clone()), window, cx);
                pick.set_selected_value(&chosen.unwrap_or_default(), window, cx);
            });
        }
    }

    // Puts the form's provider's models in the dropdown, with the form's choice picked.
    fn fill_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let models = self.models(editing.provider, &editing.model);
        let chosen =
            models.iter().find(|(id, _)| *id == editing.model).map(|(_, name)| name.clone());
        let names = models.into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        self.model.update(cx, |pick, cx| {
            pick.set_items(SearchableVec::new(names), window, cx);
            pick.set_selected_value(&chosen.unwrap_or_default(), window, cx);
        });
    }

    pub fn choose_provider(
        &mut self,
        provider: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = &mut self.editing else { return };
        if editing.provider != provider {
            (editing.provider, editing.model) = (provider, SharedString::default());
            self.fill_models(window, cx);
        }
        cx.notify();
    }

    pub fn cancel_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.signing_in = None;
        self.check_account(window, cx);
    }

    pub fn get_started(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.started = true;
        self.composer.update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }

    // Open bots hold the old connection, so they're opened again.
    fn connect_with(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.api_key = key;
        self.open.clear();
        if let Some(id) = self.current {
            self.open_bot(id, window, cx);
        }
        self.check_account(window, cx);
    }

    pub fn enter_key(&mut self, _: &UseKey, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::EnterKey;
        self.problem = None;
        self.end_call(cx);
        self.key.update(cx, |key, cx| key.focus(window, cx));
        cx.notify();
    }

    // Changes one secret and saves them all, only once they've been read from the keychain.
    pub fn change_keys(&mut self, cx: &App, change: impl FnOnce(&mut Keys)) -> Task<Result<()>> {
        let Some(keys) = &mut self.keys else {
            let unread =
                io::Error::other("Numo couldn't read its keychain entry, so it saves nothing");
            return Task::ready(Err(unread.into()));
        };
        change(keys);
        keys::save(cx, keys)
    }

    pub fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value().trim().to_owned();
        if key.is_empty() {
            return;
        }
        let saved = self.change_keys(cx, |keys| keys.set("anthropic", Some(key.clone())));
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
        let deleted = self.change_keys(cx, |keys| keys.set("anthropic", None));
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

    pub fn new_bot(&mut self, _: &NewBot, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage != Stage::Ready {
            return;
        }
        // The new bot form hides the call, so the call ends rather than listening unseen.
        self.end_call(cx);
        self.open_library(window, cx);
    }

    pub fn open_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.editing, self.problem, self.library) = (None, None, Some(0));
        self.account = false;
        self.started = true;
        self.find.update(cx, |find, cx| {
            find.set_value("", window, cx);
            find.focus(window, cx);
        });
        cx.notify();
    }

    // From the library, or a blank one when there's none.
    pub fn start_bot(
        &mut self,
        entry: Option<&Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library = None;
        let made = self.bots.len() as u8;
        let look = Look { shape: 1 + made % (SHAPES - 1), color: 1 + (made * 4) % (COLORS - 1) };
        let bot = match entry {
            Some(entry) => Bot {
                name: entry.name.into(),
                role: entry.role.into(),
                soul: entry.soul.into(),
                skills: entry.skills.iter().map(|skill| skill.to_string()).collect(),
                model: entry.model.into(),
                look: entry.look,
                ..Bot::default()
            },
            None => Bot { look, ..Bot::default() },
        };
        self.edit(None, &bot, window, cx);
    }

    // The settings panel beside the chat, which edits the bot on screen.
    pub fn settings(&self) -> Option<&Editing> {
        self.editing.as_ref().filter(|editing| editing.id.is_some())
    }

    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings().is_some() {
            return self.close_form(window, cx);
        }
        self.details = false;
        self.change_bot(window, cx);
    }

    pub fn toggle_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings().is_some() {
            self.close_form(window, cx);
            self.details = true;
        } else {
            self.details = !self.details;
        }
        cx.notify();
    }

    pub fn change_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bot) = self.current().map(|open| open.bot.clone()) else { return };
        self.edit(Some(bot.id), &bot, window, cx);
    }

    // Fills the form from a bot: one of the user's, a starter, or a blank one.
    pub fn edit(
        &mut self,
        id: Option<i64>,
        bot: &Bot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.started = true;
        self.problem = None;
        // The new bot form hides the call, whichever way it was opened.
        if id.is_none() {
            self.end_call(cx);
        }
        // An effort no longer offered falls back to the default.
        let effort = EFFORTS.iter().find(|(id, _)| *id == bot.effort).unwrap_or(&EFFORTS[0]);
        let provider = if bot.provider == CHATGPT { CHATGPT } else { CLAUDE };
        let (look, skills, model) = (bot.look, bot.skills.clone(), bot.model.clone().into());
        self.editing =
            Some(Editing { id, proposal: None, look, skills, provider, model, effort: effort.0 });
        self.fill_models(window, cx);
        self.fill_routes(window, cx);
        self.name.update(cx, |input, cx| {
            input.set_value(bot.name.clone(), window, cx);
            input.focus(window, cx);
        });
        self.role.update(cx, |input, cx| input.set_value(bot.role.clone(), window, cx));
        self.soul.update(cx, |input, cx| input.set_value(bot.soul.clone(), window, cx));
        let effort = SharedString::from(effort.1);
        self.effort.update(cx, |pick, cx| pick.set_selected_value(&effort, window, cx));
        cx.notify();
    }

    pub fn choose_look(&mut self, look: Look, cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing {
            editing.look = look;
        }
        cx.notify();
    }

    pub fn toggle_skill(&mut self, skill: &str, cx: &mut Context<Self>) {
        if let Some(editing) = &mut self.editing {
            match editing.skills.iter().position(|s| s == skill) {
                Some(at) => _ = editing.skills.remove(at),
                None => editing.skills.push(skill.into()),
            }
        }
        cx.notify();
    }

    pub fn save_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editing { id, proposal, look, skills, provider, model, effort }) =
            self.editing.clone()
        else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        let role = self.role.read(cx).value().trim().to_owned();
        let soul = self.soul.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let (provider, model, effort) = (provider.into(), model.into(), effort.into());
        let edited = Bot { name: name.clone(), role, soul, skills, look, ..Bot::default() };
        let edited = Bot { provider, model, effort, ..edited };
        // The main bot calls others by name, so two can't share one.
        let same = |bot: &Bot| Some(bot.id) != id && bot.name.eq_ignore_ascii_case(&name);
        if self.bots.iter().any(same) {
            self.problem = Some(format!("You already have a bot called {name}.").into());
            return cx.notify();
        }
        match id {
            Some(id) => {
                let Some(open) = self.open.get_mut(&id) else { return };
                match &open.job {
                    Some(job) => job.edit(&edited),
                    None => {
                        let bot = &mut open.bot;
                        (bot.name, bot.role, bot.soul) = (edited.name, edited.role, edited.soul);
                        (bot.skills, bot.look) = (edited.skills, edited.look);
                        (bot.model, bot.effort) = (edited.model, edited.effort);
                        bot.provider = edited.provider;
                        if let Some(Err(error)) = self.record.as_ref().map(|r| r.save(bot)) {
                            self.problem = Some(format!("Couldn't save this bot: {error}").into());
                            return cx.notify();
                        }
                        let saved = bot.clone();
                        self.bots
                            .iter_mut()
                            .filter(|bot| bot.id == id)
                            .for_each(|bot| *bot = saved.clone());
                    }
                }
                self.close_form(window, cx);
            }
            None => {
                let Some(record) = &self.record else { return };
                match record.create(&edited) {
                    Ok(bot) => {
                        if let Some(index) = proposal {
                            self.answer_proposal(index, Some(&bot.name));
                        }
                        let id = bot.id;
                        self.bots.insert(1.min(self.bots.len()), bot);
                        self.open_bot(id, window, cx);
                    }
                    Err(error) => {
                        self.problem = Some(format!("Couldn't make this bot: {error}").into());
                        cx.notify();
                    }
                }
            }
        }
    }

    pub fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.editing, self.problem, self.library) = (None, None, None);
        self.account = false;
        self.composer.update(cx, |composer, cx| composer.focus(window, cx));
        cx.notify();
    }

    pub fn add_folder(&mut self, _: &AddFolder, window: &mut Window, cx: &mut Context<Self>) {
        let making = self.editing.as_ref().is_some_and(|editing| editing.id.is_none());
        if self.stage != Stage::Ready || making {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose folder".into()),
        });
        let asked_for = self.current;
        cx.spawn_in(window, async move |chat, cx| {
            let Ok(Ok(Some(mut folders))) = picked.await else { return };
            let Some(folder) = folders.pop() else { return };
            _ = chat.update(cx, |chat, cx| {
                if chat.current == asked_for {
                    chat.use_folder(folder, cx);
                }
            });
        })
        .detach();
    }

    pub fn add_more_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Let it use".into()),
        });
        let asked_for = self.current;
        cx.spawn_in(window, async move |chat, cx| {
            let Ok(Ok(Some(folders))) = picked.await else { return };
            _ = chat.update(cx, |chat, cx| {
                let Some(open) = asked_for.and_then(|id| chat.open.get_mut(&id)) else { return };
                let Some(job) = &open.job else { return };
                let mut more = open.bot.more_folders.clone();
                for folder in folders {
                    if !more.contains(&folder) {
                        more.push(folder);
                    }
                }
                let asked = more.len();
                let kept = job.use_more_folders(more);
                open.problem = (kept < asked).then(|| {
                    "A folder that holds too much of your Mac was left out. Pick one inside it."
                        .into()
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove_more_folder(&mut self, folder: &Path) {
        let Some(open) = self.current() else { return };
        let Some(job) = &open.job else { return };
        let more = open.bot.more_folders.iter().filter(|kept| *kept != folder).cloned().collect();
        job.use_more_folders(more);
    }

    fn use_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(open) = self.current.and_then(|id| self.open.get_mut(&id)) else { return };
        let Some(job) = &open.job else { return };
        let failed = |error| format!("Can't use {}: {error}.", folder.display()).into();
        open.problem = job.use_folder(&folder).err().map(failed);
        cx.notify();
    }

    pub fn open_bot(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        (self.problem, self.editing, self.library) = (None, None, None);
        self.account = false;
        // A call only listens while its bot is on screen.
        if self.call.as_ref().is_some_and(|call| call.bot != id) {
            self.end_call(cx);
        }
        if !self.open.contains_key(&id) {
            match self.load(id, cx) {
                Ok(open) => _ = self.open.insert(id, open),
                Err(error) => {
                    self.problem = Some(format!("Can't open this bot: {error}.").into());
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

    fn load(&self, id: i64, cx: &mut Context<Self>) -> io::Result<OpenBot> {
        let record = self.record.clone().ok_or_else(|| io::Error::other("no records"))?;
        let places = Places {
            home: home()?,
            numo: env::current_exe()?,
            claude: claude_code::find()?,
            codex: codex::find(),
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
        Ok(OpenBot {
            bot: job.bot(),
            lines: job.lines(),
            job: Some(job),
            working: false,
            problem: None,
            fresh: None,
            _updates: listen,
        })
    }

    pub fn on_update(&mut self, id: i64, update: Update, cx: &mut Context<Self>) {
        if let Update::Usage(provider, limits) = update {
            return self.set_usage(provider, limits, cx);
        }
        if let Update::Added(Line::Remembered { .. }) = update {
            self.load_memories();
        }
        self.call_heard(id, &update, cx);
        let Some(open) = self.open.get_mut(&id) else { return };
        let showing = self.current == Some(id);
        match update {
            Update::Added(line) => {
                if matches!(line, Line::Ask(_)) {
                    open.fresh = Some(open.lines.len());
                }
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
            Update::Bot(bot) => {
                // The one that just moved on goes to the top, under the main bot.
                self.bots.retain(|other| other.id != id);
                let place = if id == self.lead { 0 } else { 1.min(self.bots.len()) };
                self.bots.insert(place, (*bot).clone());
                // A new plan is worth showing once. After that it's up to the user.
                self.details |=
                    showing && open.bot.plan.steps.is_empty() && !bot.plan.steps.is_empty();
                open.bot = *bot;
            }
            Update::Working => open.working = true,
            Update::Ended(_) => open.working = false,
            Update::Problem(problem) => open.problem = Some(problem.into()),
            Update::Usage(..) => {}
        }
        cx.notify();
    }

    pub fn load_memories(&mut self) {
        self.memories =
            self.record.as_ref().and_then(|record| record.memories().ok()).unwrap_or_default();
    }

    pub fn forget_memory(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(record) = &self.record {
            self.problem =
                record.forget_memory(id).err().map(|e| format!("Couldn't forget that: {e}").into());
        }
        self.memory_edit = self.memory_edit.take().filter(|(editing, ..)| *editing != id);
        self.load_memories();
        cx.notify();
    }

    pub fn edit_memory(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(memory) = self.memories.iter().find(|memory| memory.id == id).cloned() else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |input, cx| {
            input.set_value(memory.text.clone(), window, cx);
            input.focus(window, cx);
        });
        self.memory_edit = Some((id, input, memory.about));
        cx.notify();
    }

    pub fn memory_for(&mut self, about: About, cx: &mut Context<Self>) {
        if let Some((_, _, editing)) = &mut self.memory_edit {
            *editing = about;
        }
        cx.notify();
    }

    // Saved in the user's words. Emptied, it's forgotten.
    pub fn save_memory(&mut self, cx: &mut Context<Self>) {
        let Some((id, input, about)) = self.memory_edit.take() else { return };
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return self.forget_memory(id, cx);
        }
        if let Some(record) = &self.record {
            self.problem = record
                .change_memory(id, &text, &about)
                .err()
                .map(|e| format!("Couldn't save that: {e}").into());
        }
        self.load_memories();
        cx.notify();
    }

    pub fn cancel_memory(&mut self, cx: &mut Context<Self>) {
        self.memory_edit = None;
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
        let bot = open.bot.id;
        if sent.is_ok() {
            self.typed_on_call(bot);
        }
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
        cx.notify();
        sent.is_ok()
    }

    pub fn answer(&mut self, index: usize, answer: Answer) {
        if let Some(job) = self.current().and_then(|open| open.job.as_ref()) {
            job.answer(index, answer);
        }
    }

    pub fn answer_proposal(&self, index: usize, made: Option<&str>) {
        if let Some(job) = self.current().and_then(|open| open.job.as_ref()) {
            job.answer_proposal(index, made);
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

    pub fn make_lead(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(record) = &self.record else { return };
        match record.set_lead(id) {
            Ok(()) => {
                self.lead = id;
                self.bots.sort_by_key(|bot| bot.id != id);
            }
            Err(error) => {
                self.problem = Some(format!("Couldn't change the main bot: {error}").into())
            }
        }
        cx.notify();
    }

    pub fn forget(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let sure = window.prompt(
            PromptLevel::Warning,
            "Remove this bot?",
            Some("Its chat goes too, and its changes can't be undone any more. Your files stay as they are."),
            &["Remove", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |chat, cx| {
            if sure.await != Ok(0) {
                return;
            }
            _ = chat.update_in(cx, |chat, window, cx| {
                // Closing it first stops any work still going on.
                chat.open.remove(&id);
                if chat.call.as_ref().is_some_and(|call| call.bot == id) {
                    chat.end_call(cx);
                }
                let forgotten = chat.record.as_ref().map(|record| record.forget(id));
                if let Some(Err(error)) = forgotten {
                    chat.problem = Some(format!("Couldn't remove this bot: {error}").into());
                } else {
                    chat.bots.retain(|bot| bot.id != id);
                    _ = home().map(|home| {
                        // Set aside, so a later bot with this number can't see its files.
                        let kept = format!("bots/{id}-removed-{}", numo_core::now());
                        fs::rename(home.join(format!("bots/{id}")), home.join(kept))
                    });
                }
                if chat.current == Some(id) {
                    chat.open_bot(chat.lead, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// Kept apart from the user's files, so Claude Code never loads instructions from them.
pub fn home() -> io::Result<PathBuf> {
    let usual = || Some(env::home_dir()?.join("Library/Application Support/Numo"));
    let folder = env::var_os("NUMO_HOME").map(PathBuf::from).or_else(usual);
    let folder = folder.ok_or_else(|| io::Error::other("Can't find your home folder."))?;
    fs::create_dir_all(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    Ok(folder)
}

// The bots, the record, and the keys. Without keys, as in test runs, nothing is ever written to
// the keychain.
type Opened = (Vec<Bot>, Record, Option<Keys>);

fn open_record(cx: &App) -> Task<Result<Opened>> {
    cx.spawn(async move |cx| {
        let path = home()?.join("numo.db");
        // Test runs stay out of the real keychain.
        let given = if cfg!(feature = "driver") { env::var("NUMO_KEY").ok() } else { None };
        if let Some(key) = given {
            let record = Record::open(&path, &key)?;
            return Ok((record.bots()?, record, None));
        }
        let mut keys = keys::load(cx).await?;
        let key = match keys.get("record") {
            Some(key) => key,
            None => {
                let key = make_key(&path)?;
                keys.set("record", Some(key.clone()));
                cx.update(|cx| keys::save(cx, &keys)).await?;
                key
            }
        };
        let record = Record::open(&path, &key)?;
        if let Err(error) = record.recover_assignments() {
            eprintln!("Couldn't recover assignments: {error}");
        }
        Ok((record.bots()?, record, Some(keys)))
    })
}

fn make_key(path: &Path) -> Result<String> {
    // A new key would never open what the lost one locked.
    if path.exists() && !is_plain(path)? {
        return Err(io::Error::other("their key is missing from your keychain").into());
    }
    Ok(new_key()?)
}
