use std::{
    collections::VecDeque,
    fs,
    io::{self, Write as _},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use gpui_kit::component::speech::{SpeechError, SpeechEvent, SpeechState};
use gpui_kit::*;
use numo_core::turn::{self, Act, Ear, Speech};
use numo_core::{Bot, Ended, Line, Status, Update};

use crate::chat::{Chat, Stage, home};

// A job still going after this long gets an "On it", so the user knows it's in hand.
const ACK: Duration = Duration::from_secs(3);
// The keychain entry for the user's ElevenLabs key.
pub const VOICE_KEY: &str = "numo-elevenlabs-key";
// The voice in ElevenLabs' own examples, until the user picks one, and its fastest model.
pub const VOICE: &str = "JBFqnCBsd6RMkjVDRZzb";
const MODEL: &str = "eleven_flash_v2_5";
// One row of the voice drum.
pub const ROW: f32 = 34.;

pub struct Call {
    pub bot: i64,
    pub hearing: Entity<SpeechState>,
    // Said and not answered yet.
    pub waiting: bool,
    pub trouble: Option<SharedString>,
    // Filling the window, rather than tucked into the message box.
    pub full: bool,
    pub muted: bool,
    pub started: Instant,
    voice: Option<Child>,
    // Everything said in this go, so the mic can tell its echo from the user cutting in.
    saying: String,
    // The sentence being said, for the caption.
    pub now: String,
    // Sentences ready to be said, each with its sound once that's been asked for.
    queue: VecDeque<Said>,
    // The reply being read out as it streams in: its line, and how far has been queued.
    reading: Option<(usize, usize)>,
    // The user cut in, so the rest of this reply is skipped until they speak again.
    cut: bool,
    // Something of this job was said out loud, so it doesn't end on a bare "Done".
    spoke: bool,
    // Fetching the reply's sound from ElevenLabs.
    preparing: bool,
    // When the user has finished, and what words heard over the bot mean.
    ear: Ear,
    // The voice is paused while it's unclear whether the user is cutting in.
    paused: bool,
    _pause: Option<Task<()>>,
    _hold: Option<Task<()>>,
    _ack: Option<Task<()>>,
    _voice: Option<Task<()>>,
    _tick: Option<Task<()>>,
    _heard: Subscription,
}

struct Said {
    text: String,
    sound: Option<Task<io::Result<PathBuf>>>,
}

pub enum Phase {
    Listening,
    Speaking,
}

impl Call {
    pub fn phase(&self) -> Phase {
        if self.voice.is_some() || self.preparing { Phase::Speaking } else { Phase::Listening }
    }
}

impl Call {
    fn hush(&mut self) {
        if let Some(mut voice) = self.voice.take() {
            _ = voice.kill();
        }
        (self.preparing, self.paused, self._voice, self._hold) = (false, false, None, None);
        self.queue.clear();
        self.now.clear();
        clear_voice();
    }

    // Pauses or carries on the voice where it is, rather than stopping it.
    fn pause(&mut self, on: bool) {
        if let Some(voice) = &self.voice
            && self.paused != on
        {
            let signal = if on { "-STOP" } else { "-CONT" };
            _ = Command::new("/bin/kill").args([signal, &voice.id().to_string()]).status();
        }
        self.paused = on && self.voice.is_some();
    }
}

// Where the reply can be cut so far, and what's before the cut, ready to be said. Cuts come after
// a sentence or a line, never inside code or a table, so each piece reads well alone.
fn ready(reply: &str, from: usize, done: bool) -> Option<(usize, String)> {
    let rest = reply.get(from..)?;
    let cut = if done {
        reply.len()
    } else {
        let mut cut = None;
        let mut fences = reply[..from].matches("```").count();
        let mut line_start = reply[..from].rfind('\n').map_or(0, |at| at + 1);
        let mut chars = rest.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let at = from + at;
            if reply[at..].starts_with("```") {
                fences += 1;
            }
            let next = chars.peek().map(|&(_, next)| next);
            let in_table = reply[line_start..].trim_start().starts_with('|');
            let sentence = matches!(c, '.' | '!' | '?') && next.is_some_and(char::is_whitespace);
            if fences.is_multiple_of(2) && (c == '\n' || (sentence && !in_table)) {
                cut = Some(at + c.len_utf8());
            }
            if c == '\n' {
                line_start = at + 1;
            }
        }
        cut?
    };
    Some((cut, spoken(&reply[from..cut])))
}

impl Drop for Call {
    fn drop(&mut self) {
        if let Some(voice) = &mut self.voice {
            _ = voice.kill();
        }
        clear_voice();
    }
}

impl Chat {
    pub fn start_call(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.current else { return };
        // A call already on with this bot comes back to the front instead of starting over.
        if self.call.as_ref().is_some_and(|call| call.bot == bot) {
            return self.show_call(true, cx);
        }
        self.end_call(cx);
        let hearing = cx.new(SpeechState::new);
        // Leave the live captions in SpeechState exactly as heard.
        let heard = cx.subscribe(&hearing, |chat, _, event: &SpeechEvent, cx| match event {
            SpeechEvent::Started => {
                if let Some(call) = &mut chat.call {
                    call.ear.started();
                    call.pause(false);
                }
            }
            SpeechEvent::Final(text) => chat.heard(&SpeechEvent::Final(clean(text).into()), cx),
            _ => chat.heard(event, cx),
        });
        self.call = Some(Call {
            bot,
            hearing,
            waiting: false,
            trouble: None,
            full: true,
            muted: false,
            started: Instant::now(),
            voice: None,
            saying: String::new(),
            now: String::new(),
            queue: VecDeque::new(),
            reading: None,
            cut: false,
            spoke: false,
            preparing: false,
            ear: Ear::default(),
            paused: false,
            _pause: None,
            _hold: None,
            _ack: None,
            _voice: None,
            _tick: None,
            _heard: heard,
        });
        // The call's clock moves on each second.
        let tick = cx.spawn(async move |chat, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let on = chat.update(cx, |chat, cx| {
                    cx.notify();
                    chat.call.is_some()
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        });
        if let Some(call) = &mut self.call {
            call._tick = Some(tick);
        }
        // A demo bot can't answer, so there's nothing to listen for.
        if self.open.get(&bot).is_some_and(|open| open.job.is_some()) {
            self.listen(cx);
        }
        cx.notify();
    }

    pub fn end_call(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = self.call.take() {
            call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        }
        cx.notify();
    }

    pub fn show_call(&mut self, full: bool, cx: &mut Context<Self>) {
        if let Some(call) = &mut self.call {
            call.full = full;
        }
        cx.notify();
    }

    // Muted, the mic is off: nothing is heard, sent or taken as cutting in.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.muted = !call.muted;
        if call.muted {
            (call._pause, call._hold) = (None, None);
            call.pause(false);
            call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        } else {
            self.listen(cx);
        }
        cx.notify();
    }

    // Tapping the bot while it talks cuts it off, and after a problem tries again.
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.cut |= matches!(call.phase(), Phase::Speaking);
        call.hush();
        call.saying.clear();
        call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        call.trouble = None;
        self.listen(cx);
        cx.notify();
    }

    fn acknowledge(&mut self, cx: &mut Context<Self>) {
        self.mention("On it.", cx);
    }

    // Fills a silence while the bot works: said only when nothing else is, and never counted as
    // the answer, so the job still ends with one.
    fn mention(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(call) = &self.call else { return };
        let talking = !call.hearing.read(cx).transcript().is_empty();
        if !call.waiting || !matches!(call.phase(), Phase::Listening) || talking {
            return;
        }
        let spoke = call.spoke;
        self.say_next(text.to_owned(), cx);
        if let Some(call) = &mut self.call {
            call.spoke = spoke;
        }
    }

    // Something typed during the call gets its answer read out too.
    pub fn typed_on_call(&mut self, bot: i64) {
        if let Some(call) = self.call.as_mut().filter(|call| call.bot == bot) {
            (call.waiting, call.cut, call.spoke) = (true, false, false);
        }
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        match &self.call {
            Some(call) if call.muted => {}
            Some(call) if self.on_screen(call.bot) => {
                call.hearing.update(cx, |hearing, cx| hearing.start(cx));
            }
            Some(_) => self.end_call(cx),
            None => {}
        }
    }

    // Never listen for a bot that isn't on screen.
    fn on_screen(&self, bot: i64) -> bool {
        let new_bot = self.editing.as_ref().is_some_and(|editing| editing.id.is_none());
        self.stage == Stage::Ready && self.current == Some(bot) && !new_bot
    }

    fn heard(&mut self, event: &SpeechEvent, cx: &mut Context<Self>) {
        let Some(bot) = self.call.as_ref().map(|call| call.bot) else { return };
        if !self.on_screen(bot) {
            return self.end_call(cx);
        }
        let Some(call) = &mut self.call else { return };
        match event {
            SpeechEvent::Partial(heard) => {
                let speaking = matches!(call.phase(), Phase::Speaking);
                let speech = speaking.then_some(Speech { said: &call.saying, now: &call.now });
                let mut act = call.ear.partial(heard, speech);
                // A cut-in stops the voice at once, and the user's words so far are kept.
                if act == Act::Cut {
                    call.cut = true;
                    call.hush();
                    call.saying.clear();
                    act = call.ear.partial(heard, None);
                }
                match act {
                    Act::Wait(wait) => self.end_after(wait, cx),
                    Act::Hold => {
                        call.pause(true);
                        let session = call.ear.session();
                        call._hold = Some(cx.spawn(async move |chat, cx| {
                            cx.background_executor().timer(turn::HOLD).await;
                            _ = chat.update(cx, |chat, cx| chat.unhold(session, cx));
                        }));
                    }
                    Act::Resume => {
                        call.pause(false);
                        call._hold = None;
                    }
                    Act::Nothing | Act::Cut => {}
                }
            }
            SpeechEvent::Final(_) if matches!(call.phase(), Phase::Speaking) => self.listen(cx),
            SpeechEvent::Final(text) => {
                call._pause = None;
                let Some(text) = call.ear.take(text) else { return self.listen(cx) };
                let said = self
                    .open
                    .get(&call.bot)
                    .and_then(|open| open.job.as_ref())
                    .map(|job| job.say(&text));
                match said {
                    Some(Ok(())) => {
                        (call.waiting, call.cut, call.spoke) = (true, false, false);
                        call._ack = Some(cx.spawn(async move |chat, cx| {
                            cx.background_executor().timer(ACK).await;
                            _ = chat.update(cx, |chat, cx| chat.acknowledge(cx));
                        }));
                        // Listening goes on while the bot works, so the user can add to the job.
                        self.listen(cx);
                    }
                    Some(Err(error)) => self.speak(&error.to_string(), cx),
                    None => self.speak("This bot is only a demo, so it can't answer.", cx),
                }
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
            }
            SpeechEvent::Error(error) => call.trouble = Some(trouble(error).into()),
            _ => {}
        }
        cx.notify();
    }

    // Sends what was heard once the user has paused this long, unless they go on or it's already
    // been sent. A timer from an earlier session never ends this one.
    fn end_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let (hearing, session) = (call.hearing.clone(), call.ear.session());
        call._pause = Some(cx.spawn(async move |chat, cx| {
            cx.background_executor().timer(wait).await;
            _ = chat.update(cx, |chat, cx| {
                if chat.call.as_ref().is_some_and(|call| call.ear.due(session)) {
                    hearing.update(cx, |hearing, cx| hearing.stop(cx));
                }
            });
        }));
    }

    // The unclear word came to nothing, so the voice carries on and listening starts afresh.
    fn unhold(&mut self, session: u64, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        if call.ear.unhold(session) {
            call.pause(false);
            call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
            self.listen(cx);
        }
    }

    // Sends what's been heard so far without waiting for a pause.
    pub fn send_now(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = &self.call {
            call.hearing.update(cx, |hearing, cx| hearing.stop(cx));
        }
    }

    pub fn call_heard(&mut self, id: i64, update: &Update, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        if call.bot != id {
            return;
        }
        match update {
            // Replies are read a sentence at a time as they stream in, so the bot starts talking
            // as soon as it has something to say.
            Update::Added(Line::Reply(text)) if call.waiting => {
                let index = self.open.get(&id).map_or(0, |open| open.lines.len());
                self.read(index, text, false, cx);
            }
            Update::Changed(index, Line::Reply(text)) if call.waiting => {
                self.read(*index, text, false, cx)
            }
            Update::Ended(Ended::Done) if call.waiting => {
                call.waiting = false;
                if let Some((index, _)) = call.reading
                    && let Some(Line::Reply(text)) =
                        self.open.get(&id).and_then(|open| open.lines.get(index)).cloned()
                {
                    self.read(index, &text, true, cx);
                }
                if self.call.as_ref().is_some_and(|call| !call.spoke && !call.cut) {
                    self.say_next("Done.".into(), cx);
                }
            }
            // A failure is said as one, never as "Done", and a stop the user made needs no words.
            Update::Ended(Ended::Failed(reason)) if call.waiting => {
                call.waiting = false;
                let first = reason.split_inclusive(['.', '\n']).next().unwrap_or(reason).trim();
                self.speak(&format!("That didn't work. {first}"), cx);
            }
            Update::Ended(Ended::Stopped) => call.waiting = false,
            // The plan moving on is said out loud, so a long job isn't a long silence.
            Update::Bot(bot) if call.waiting => {
                let doing =
                    |bot: &Bot| bot.plan.steps.iter().position(|s| s.status == Status::Doing);
                let before = self.open.get(&id).and_then(|open| doing(&open.bot));
                if let Some(now) = doing(bot).filter(|now| Some(*now) != before) {
                    self.mention(&format!("Next: {}.", bot.plan.steps[now].title), cx);
                }
            }
            Update::Added(Line::Card { .. }) => {
                self.say_next("There's something on your screen for you to answer.".into(), cx)
            }
            _ => {}
        }
    }

    // Queues what's new in a streaming reply. After the user cuts in it's skipped, not queued.
    fn read(&mut self, index: usize, text: &str, done: bool, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        // A new reply line means the one before it is finished.
        if let Some((old, from)) = call.reading.filter(|(old, _)| *old != index) {
            let earlier = self.open.get(&call.bot).and_then(|open| open.lines.get(old));
            if let Some(Line::Reply(earlier)) = earlier.cloned() {
                call.reading = Some((old, earlier.len()));
                if let Some((_, rest)) = ready(&earlier, from, true).filter(|_| !call.cut) {
                    self.say_next(rest, cx);
                }
            }
        }
        let Some(call) = &mut self.call else { return };
        let from = call.reading.filter(|(at, _)| *at == index).map_or(0, |(_, from)| from);
        let Some((to, piece)) = ready(text, from, done) else { return };
        call.reading = Some((index, to));
        if !call.cut {
            self.say_next(piece, cx);
        }
    }

    // Says this straight away, cutting off anything still being said.
    fn speak(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.hush();
        call.saying.clear();
        self.say_next(text.to_owned(), cx);
    }

    // Says this once what's ahead of it has been said, listening all the while so the user can
    // talk over it.
    fn say_next(&mut self, text: String, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        let Some(call) = &mut self.call else { return };
        if text.is_empty() {
            return;
        }
        call.spoke = true;
        call.saying += &format!("{text} ");
        call.queue.push_back(Said { text, sound: None });
        if matches!(call.phase(), Phase::Listening) {
            self.listen(cx);
            self.say_first(cx);
        } else {
            self.fetch_next(cx);
        }
        cx.notify();
    }

    // ElevenLabs' sound for the text, if the user gave a key.
    fn fetch(&self, text: &str, cx: &mut Context<Self>) -> Option<Task<io::Result<PathBuf>>> {
        let (key, voice, text) = (self.voice_key.clone()?, self.voice.clone(), text.to_owned());
        let folder = voice_folder().ok()?;
        Some(cx.background_spawn(async move { eleven(&key, &voice, &text, &folder) }))
    }

    // Asks for the next sentence's sound while this one plays, so there's no gap between them.
    fn fetch_next(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &self.call else { return };
        let Some(next) = call.queue.front().filter(|said| said.sound.is_none()) else { return };
        let sound = self.fetch(&next.text.clone(), cx);
        if let Some(next) = self.call.as_mut().and_then(|call| call.queue.front_mut()) {
            next.sound = sound;
        }
    }

    // Says the first sentence in the queue, with ElevenLabs if the user gave a key, else with the
    // Mac's own voice. With nothing left, goes back to just listening.
    fn say_first(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let Some(said) = call.queue.pop_front() else {
            // Words heard over the bot are only its echo, unless the user started talking as it
            // finished: then they're kept and sent after a pause.
            let heard = call.hearing.read(cx).transcript();
            let kept = call.ear.speech_ended(&heard, &call.saying);
            call.saying.clear();
            call.now.clear();
            if !kept {
                call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
            }
            // It keeps listening while the bot works, so the user can add to the job.
            self.listen(cx);
            if kept {
                self.end_after(turn::pause_for(&heard), cx);
            }
            return;
        };
        call.now = said.text.clone();
        let text = said.text;
        let Some(sound) = said.sound.or_else(|| self.fetch(&text, cx)) else {
            return self.play(mac_voice(&text), None, cx);
        };
        let Some(call) = &mut self.call else { return };
        call.preparing = true;
        call._voice = Some(cx.spawn(async move |chat, cx| {
            let audio = sound.await;
            _ = chat.update(cx, |chat, cx| {
                let Some(call) = &mut chat.call else { return };
                call.preparing = false;
                match audio {
                    Ok(audio) => {
                        let playing = Command::new("/usr/bin/afplay").arg(&audio).spawn();
                        chat.play(playing, Some(audio), cx)
                    }
                    Err(error) => {
                        let bot = call.bot;
                        if let Some(open) = chat.open.get_mut(&bot) {
                            open.problem = Some(format!("ElevenLabs didn't answer ({error}), so the Mac's voice read that.").into());
                        }
                        chat.play(mac_voice(&text), None, cx);
                    }
                }
            });
        }));
        cx.notify();
    }

    // Plays the voice, then deletes its own sound file, and only that one.
    fn play(&mut self, voice: io::Result<Child>, sound: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let gone = move || _ = sound.as_ref().map(fs::remove_file);
        let Ok(voice) = voice else {
            gone();
            return self.say_first(cx);
        };
        call.voice = Some(voice);
        // A sound that arrives while the user may be cutting in waits paused.
        if call.ear.held() {
            call.pause(true);
        }
        self.fetch_next(cx);
        let Some(call) = &mut self.call else { return };
        call._voice = Some(cx.spawn(async move |chat, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let done = chat.update(cx, |chat, cx| {
                    let Some(call) = &mut chat.call else { return true };
                    let Some(voice) = &mut call.voice else { return true };
                    if matches!(voice.try_wait(), Ok(None)) {
                        return false;
                    }
                    call.voice = None;
                    chat.say_first(cx);
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
            gone();
        }));
        cx.notify();
    }

    pub fn save_voice_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.voice_input.read(cx).value().trim().to_owned();
        if key.is_empty() {
            return;
        }
        if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            self.voice_problem = Some("That doesn't look like an ElevenLabs key.".into());
            return cx.notify();
        }
        self.voice_problem = Some("Checking the key…".into());
        cx.notify();
        cx.spawn_in(window, async move |chat, cx| {
            let tried = key.clone();
            let listed = cx.background_spawn(async move { voices(&tried) }).await;
            _ = chat.update_in(cx, |chat, window, cx| {
                let listed = match listed {
                    Err(error) if cannot_list(&error) => {
                        chat.voice_problem = Some("This key can't see your voices, so calls use ElevenLabs' default voice. To pick one, set Voices to Read for the key in ElevenLabs, then add it again.".into());
                        Ok(Vec::new())
                    }
                    listed => {
                        chat.voice_problem = None;
                        listed
                    }
                };
                match listed {
                    Ok(voices) => {
                        chat.voices = voices;
                        chat.voice_input.update(cx, |input, cx| input.set_value("", window, cx));
                        chat.voice_key = Some(key);
                        chat.keep_voice(cx);
                    }
                    Err(error) => {
                        chat.voice_problem = Some(format!("ElevenLabs said no: {error}.").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Plays a voice once, so the user hears what they picked.
    pub fn choose_voice(&mut self, id: String, name: &str, cx: &mut Context<Self>) {
        self.voice = id;
        self.keep_voice(cx);
        if self.call.is_some() {
            self.speak(&format!("Hi, I'm {name}."), cx);
        }
        cx.notify();
    }

    // Scrolling turns the voice drum a row at a time.
    pub fn scroll_voices(&mut self, by: f32, cx: &mut Context<Self>) {
        self.turning += by;
        while self.turning.abs() >= ROW {
            let step = -self.turning.signum();
            self.turning += step * ROW;
            self.turn_voice(step as i32, cx);
        }
    }

    // Shows the next voice at once, and plays it once the drum stops.
    pub fn turn_voice(&mut self, by: i32, cx: &mut Context<Self>) {
        let at = self.voices.iter().position(|(id, _)| *id == self.voice).unwrap_or(0) as i32;
        let to = (at + by).clamp(0, self.voices.len() as i32 - 1);
        let Some((id, name)) = self.voices.get(to as usize).cloned() else { return };
        if to == at && id == self.voice {
            return;
        }
        (self.voice, self.turned) = (id.clone(), (to - at).signum() as f32);
        self._settle = Some(cx.spawn(async move |chat, cx| {
            cx.background_executor().timer(Duration::from_millis(550)).await;
            _ = chat.update(cx, |chat, cx| chat.choose_voice(id, &name, cx));
        }));
        cx.notify();
    }

    // The key goes in the keychain with the chosen voice as its account name.
    fn keep_voice(&mut self, cx: &mut Context<Self>) {
        let Some(key) = &self.voice_key else { return };
        let saved = cx.write_credentials(VOICE_KEY, &self.voice, key.as_bytes());
        cx.spawn(async move |chat, cx| {
            if let Err(error) = saved.await {
                _ = chat.update(cx, |chat, cx| {
                    chat.voice_problem = Some(format!("Couldn't save the key: {error}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn forget_voice_key(&mut self, cx: &mut Context<Self>) {
        let deleted = cx.delete_credentials(VOICE_KEY);
        cx.spawn(async move |chat, cx| {
            let deleted = deleted.await;
            _ = chat.update(cx, |chat, cx| {
                match deleted {
                    Ok(()) => (chat.voice_key, chat.voices) = (None, Vec::new()),
                    Err(error) => {
                        chat.voice_problem =
                            Some(format!("Couldn't remove the key: {error}").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn mac_voice(text: &str) -> io::Result<Child> {
    let mut voice = Command::new("/usr/bin/say")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = voice.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    Ok(voice)
}

// A reply is already in the encrypted record, so its sound isn't kept anywhere else. A request
// still running when this clears leaves its file until the next clear, the call's end or a restart.
pub fn clear_voice() {
    _ = home().map(|home| fs::remove_dir_all(home.join("voice")));
}

fn voice_folder() -> io::Result<PathBuf> {
    let folder = home()?.join("voice");
    fs::create_dir_all(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    Ok(folder)
}

// Turns a reply into speech with ElevenLabs and returns where the sound was saved: a file of
// its own, readable only by the user, so two replies can't trip over each other.
fn eleven(key: &str, voice: &str, text: &str, folder: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let body = serde_json::json!({ "text": text, "model_id": MODEL }).to_string();
    let path = format!("text-to-speech/{voice}?output_format=mp3_44100_128");
    let sound = ask_eleven(key, &path, Some(&body))?;
    // Cutting in may have cleared the folder meanwhile, so it's made private again.
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    let audio = folder.join(format!("reply-{}.mp3", NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&audio)?;
    file.write_all(&sound)?;
    Ok(audio)
}

// The voices on the user's ElevenLabs account, as ids and names. Also tells whether a key works.
pub fn voices(key: &str) -> io::Result<Vec<(String, String)>> {
    let listed: serde_json::Value = serde_json::from_slice(&ask_eleven(key, "voices", None)?)?;
    let mut voices: Vec<(String, String)> = listed["voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            Some((voice["voice_id"].as_str()?.to_owned(), voice_name(voice["name"].as_str()?)))
        })
        .collect();
    voices.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(voices)
}

// A voice's name without the description some voices carry in it, as in "Nick - Clear, Upbeat".
// A hyphen inside a name, as in "Mary-Jane", stays.
fn voice_name(full: &str) -> String {
    let cut =
        [" - ", "- ", " -", " – ", " | ", " ("].iter().filter_map(|mark| full.find(mark)).min();
    let name = cut.map_or(full, |cut| &full[..cut]).trim();
    if name.is_empty() { full.trim() } else { name }.to_owned()
}

// curl's settings, read from stdin: the key, and what's sent, so neither touches the disk.
fn settings(key: &str, body: Option<&str>) -> String {
    let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let mut settings = format!("header = \"xi-api-key: {}\"\n", quoted(key));
    if let Some(body) = body {
        settings += "header = \"Content-Type: application/json\"\n";
        settings += &format!("data-binary = \"{}\"\n", quoted(body));
    }
    settings
}

fn ask_eleven(key: &str, path: &str, body: Option<&str>) -> io::Result<Vec<u8>> {
    let mut curl = Command::new("/usr/bin/curl");
    // The status comes last, after the body, so ElevenLabs' own explanation can be shown.
    curl.args(["-sS", "--max-time", "30", "-w", "\n%{http_code}", "-K", "-"]);
    let mut curl = curl
        .arg(format!("https://api.elevenlabs.io/v1/{path}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // The key goes in on stdin, so it never shows in the list of running programs.
    if let Some(mut stdin) = curl.stdin.take() {
        stdin.write_all(settings(key, body).as_bytes())?;
    }
    let done = curl.wait_with_output()?;
    if !done.status.success() {
        let said = String::from_utf8_lossy(&done.stderr);
        return Err(io::Error::other(said.trim().trim_start_matches("curl: ").to_owned()));
    }
    let mut body = done.stdout;
    let cut = body.iter().rposition(|&byte| byte == b'\n').unwrap_or(0);
    let status: u16 = String::from_utf8_lossy(&body[cut..]).trim().parse().unwrap_or(0);
    body.truncate(cut);
    if status < 400 {
        return Ok(body);
    }
    Err(io::Error::other(refusal(&body, status)))
}

fn refusal(body: &[u8], status: u16) -> String {
    let refused: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let message = refused["detail"]["message"].as_str().or(refused["detail"].as_str());
    // A new ElevenLabs key has no access to anything until the user turns it on.
    match message {
        Some(message) if message.contains("text_to_speech") => NEEDS_SPEECH.into(),
        Some(message) if message.contains("voices_read") => NEEDS_VOICES.into(),
        Some(message) => message.trim_end_matches('.').to_owned(),
        None => format!("it answered {status}"),
    }
}

// A key that may speak but not list the account's voices still works, with the default voice.
fn cannot_list(error: &io::Error) -> bool {
    error.to_string() == NEEDS_VOICES
}

const NEEDS_SPEECH: &str = "the key needs Text to Speech set to Access in ElevenLabs";
const NEEDS_VOICES: &str = "the key needs Voices set to Read in ElevenLabs";

fn trouble(error: &SpeechError) -> String {
    match error {
        SpeechError::PermissionDenied => {
            "Numo can't hear you. Allow the microphone and speech recognition for Numo in System Settings, Privacy & Security.".into()
        }
        SpeechError::NoInputDevice => "No microphone is connected.".into(),
        SpeechError::Unsupported => {
            "This Mac can't recognise speech offline yet. Turn on Dictation in System Settings, Keyboard, then try again.".into()
        }
        error => format!("Couldn't hear you: {error}."),
    }
}

// Leave ambiguous words like "like" and "well" for the bot to interpret.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut previous = "";
    let mut quoted = false;
    for word in text.split_whitespace() {
        let quotes = word.matches(['"', '“', '”', '`']).count();
        let literal = quoted || quotes > 0;
        quoted ^= quotes % 2 == 1;
        let key = word.trim_end_matches([',', '.', '?', '!', '…']).to_ascii_lowercase();
        let filler =
            matches!(key.as_str(), "um" | "umm" | "ummm" | "uh" | "uhh" | "uhhh" | "erm" | "hmm");
        let stutter = previous.eq_ignore_ascii_case(word)
            && matches!(key.as_str(), "i" | "we" | "the" | "can" | "could" | "what" | "please");
        if !literal && (filler || stutter) {
            if out.ends_with(',') {
                out.pop();
            }
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        previous = word.trim_end_matches(',');
    }
    out
}

// A reply as it sounds: tables, code and markdown marks are for reading.
fn spoken(reply: &str) -> String {
    let mut code = false;
    let mut out = Vec::new();
    for line in reply.lines().map(str::trim) {
        if line.starts_with("```") {
            code = !code;
            continue;
        }
        if code || line.starts_with('|') || line.is_empty() {
            continue;
        }
        out.push(line.trim_start_matches(['#', '-', '*', '>', ' ']).replace(['*', '`'], ""));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::{ready, refusal, spoken, voice_name};

    // Cuts a streaming reply into pieces the way a call reads it out.
    fn pieces(reply: &str) -> Vec<String> {
        let (mut from, mut said) = (0, Vec::new());
        for end in 1..=reply.len() {
            let Some(sofar) = reply.get(..end) else { continue };
            if let Some((to, piece)) = ready(sofar, from, false) {
                (from, _) = (to, said.push(piece));
            }
        }
        said.extend(ready(reply, from, true).map(|(_, piece)| piece));
        said.into_iter().filter(|piece| !piece.trim().is_empty()).collect()
    }

    #[test]
    fn replies_are_read_a_sentence_at_a_time() {
        assert_eq!(pieces("Found three. Moving them now"), ["Found three.", "Moving them now"]);
        assert_eq!(pieces("It costs 3.5 dollars! Right?"), ["It costs 3.5 dollars!", "Right?"]);
        let code = "Run this:\n```\nls. -la\n```\nDone.";
        assert_eq!(pieces(code), ["Run this:", "Done."]);
        let table = "| a. b | c |\n|---|---|\nThat's all.";
        assert_eq!(pieces(table), ["That's all."]);
    }

    #[test]
    fn elevenlabs_says_why_it_refused() {
        let body = br#"{"detail":{"code":"missing_permissions","message":"The API key you used is missing the permission voices_read."}}"#;
        assert_eq!(refusal(body, 401), super::NEEDS_VOICES);
        assert!(super::cannot_list(&std::io::Error::other(refusal(body, 401))));
        assert_eq!(refusal(b"<html>", 502), "it answered 502");
        let wrong = br#"{"detail":{"message":"API key must be exactly 51 characters, got 49."}}"#;
        assert_eq!(refusal(wrong, 400), "API key must be exactly 51 characters, got 49");
    }

    #[test]
    fn what_is_sent_to_elevenlabs_never_touches_the_disk() {
        // Reads a quoted setting back the way curl does.
        let unquote = |line: &str| {
            let quoted = line.split_once(" = \"").unwrap().1.strip_suffix('"').unwrap();
            let mut chars = quoted.chars();
            let mut text = String::new();
            while let Some(c) = chars.next() {
                text.push(if c == '\\' { chars.next().unwrap() } else { c });
            }
            text
        };
        let body = r#"{"text":"She said \"hi\" in C:\\x"}"#;
        let settings = super::settings("k_1", Some(body));
        let lines: Vec<&str> = settings.lines().collect();
        assert_eq!(unquote(lines[0]), "xi-api-key: k_1");
        assert_eq!(unquote(lines[2]), body);
    }

    #[test]
    fn a_voice_is_shown_by_its_name_alone() {
        for full in [
            "Nick- Clear,Upbeat,Marketing",
            "Nick - Clear, Upbeat",
            "Nick (British)",
            "Nick | Narration",
        ] {
            assert_eq!(voice_name(full), "Nick", "{full}");
        }
        assert_eq!(voice_name("Mary-Jane"), "Mary-Jane");
        assert_eq!(voice_name("- Clear"), "- Clear");
    }

    #[test]
    fn replies_are_read_without_markdown() {
        let reply =
            "## Found\n\n- **March** has `three`\n| File | Total |\n|---|---|\n```\nls\n```\nDone.";
        assert_eq!(spoken(reply), "Found March has three Done.");
    }

    #[test]
    fn only_clear_hesitations_drop_out() {
        use super::clean;
        assert_eq!(
            clean("Um, could could you, uh, check the the totals?"),
            "could you check the totals?"
        );
        assert_eq!(clean("Hmm…  uh, um."), "");
        assert_eq!(
            clean("I, um, I like 4 4, no, 5. Don't change um.txt."),
            "I like 4 4, no, 5. Don't change um.txt."
        );
        assert_eq!(clean("Find “well um I I” in `um`."), "Find “well um I I” in `um`.");
    }
}
