use std::{
    collections::VecDeque,
    fs,
    io::{self, Write as _},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};

use gpui_kit::component::speech::{SpeechError, SpeechEvent, SpeechState};
use gpui_kit::*;
use numo_core::floor::{Decision, Floor, State, Turn};
use numo_core::turn::{self, Act, Ear, Speech};
use numo_core::{Bot, Ended, Line, Status, Update, progress, prompts, smart_turn};

use crate::audio::{Audio, RATE};
use crate::chat::{Chat, Stage, home};

// A job still quiet after this long gets an "On it", so the user knows it's in hand, but at most
// once in a while so it doesn't become a habit.
const ACK: Duration = Duration::from_millis(1500);
const ACK_AGAIN: Duration = Duration::from_secs(30);
// How long after a bare "wait" the bot hands the floor back, if the user has gone quiet.
const YIELD: Duration = Duration::from_millis(700);
// The keychain entry for the user's ElevenLabs key.
// The voice in ElevenLabs' own examples, until the user picks one.
pub const VOICE: &str = "JBFqnCBsd6RMkjVDRZzb";
// ElevenLabs' most expressive real-time model, and its fast one for accounts without it.
const MODELS: [&str; 2] = ["eleven_v4_turbo", "eleven_flash_v2_5"];
// Set once the expressive model has failed, so every sentence doesn't try it again first.
static PLAIN_VOICE: AtomicBool = AtomicBool::new(false);
// One row of the voice drum.
pub const ROW: f32 = 34.;

pub struct Call {
    pub bot: i64,
    pub hearing: Entity<SpeechState>,
    // Said and not answered yet.
    pub waiting: bool,
    pub trouble: Option<SharedString>,
    pub muted: bool,
    pub started: Instant,
    // The mic and the voice, on one engine so the mic doesn't hear the bot.
    pub audio: Audio,
    // A sentence is playing.
    playing: bool,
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
    // What words heard over the bot mean.
    ear: Ear,
    // Whether the user is still holding the floor, or has finished their turn.
    floor: Floor,
    // The recognizer's current session, as a segment of the turn.
    segment: u64,
    // A quiet "mm-hm", made once per call, and whether it's playing.
    cue: Option<Vec<f32>>,
    cueing: bool,
    // The end-of-turn model, for this call only, or why it isn't in use, so pauses are judged
    // by words alone.
    model: Option<std::sync::Arc<smart_turn::Model>>,
    pub by_words: Option<String>,
    // Sentences of this answer heard in full, and how far into the playing one the user is.
    told: String,
    clock: Clock,
    // How much of the answer the user heard before cutting in, for the bot's next turn.
    cut_off: Option<String>,
    // The user asked out loud for the work to stop.
    cancelling: bool,
    // How far into which reply line has been said, so words appear as they're spoken.
    shown: Option<(usize, usize)>,
    // The floor was handed back after this cut-in, so it isn't handed back twice.
    yielded: bool,
    _yield: Option<Task<()>>,
    acked: Option<Instant>,
    // The voice is paused while it's unclear whether the user is cutting in.
    paused: bool,
    _finish: Option<Task<()>>,
    _floor: Option<Task<()>>,
    _cue: Option<Task<()>>,
    _model: Option<Task<()>>,
    _score: Option<Task<()>>,
    _hold: Option<Task<()>>,
    _ack: Option<Task<()>>,
    _voice: Option<Task<()>>,
    _tick: Option<Task<()>>,
    _heard: Subscription,
}

struct Said {
    text: String,
    sound: Option<Task<io::Result<Sound>>>,
    // Where this sentence ends in its reply line, so the chat shows it as it's said.
    upto: Option<(usize, usize)>,
}

// How long the playing sentence has been heard for, not counting pauses.
#[derive(Default)]
struct Clock {
    before: Duration,
    since: Option<Instant>,
    length: Duration,
}

impl Clock {
    fn start(length: Duration) -> Self {
        Clock { before: Duration::ZERO, since: Some(Instant::now()), length }
    }

    fn pause(&mut self, on: bool) {
        if !on {
            self.since.get_or_insert_with(Instant::now);
        } else if let Some(since) = self.since.take() {
            self.before += since.elapsed();
        }
    }

    fn played(&self) -> f32 {
        let so_far = self.before + self.since.map_or(Duration::ZERO, |since| since.elapsed());
        so_far.as_secs_f32() / self.length.as_secs_f32().max(0.001)
    }
}

// A sentence's voice, and why ElevenLabs didn't make it if the Mac's voice stood in.
struct Sound {
    samples: Vec<f32>,
    trouble: Option<String>,
}

pub enum Phase {
    Listening,
    Speaking,
}

impl Call {
    pub fn phase(&self) -> Phase {
        if self.playing || self.preparing { Phase::Speaking } else { Phase::Listening }
    }

    // How much of this reply line to show: only what has been said so far, unless the user cut
    // in, when it's all shown.
    pub fn shown(&self, index: usize) -> Option<usize> {
        let (line, _) = self.reading.filter(|(line, _)| *line == index && !self.cut)?;
        Some(self.shown.filter(|(at, _)| *at == line).map_or(0, |(_, upto)| upto))
    }
}

impl Call {
    fn hush(&mut self) {
        self.audio.hush();
        (self.playing, self.preparing, self.paused, self._voice, self._hold) =
            (false, false, false, None, None);
        self.queue.clear();
        self.now.clear();
        clear_voice();
    }

    // Notes how much of the answer was heard, when the user cuts it off.
    fn note_cut_off(&mut self) {
        if self.playing || self.preparing || !self.queue.is_empty() {
            let now = if self.playing { self.now.as_str() } else { "" };
            self.cut_off = Some(turn::heard_of(&self.told, now, self.clock.played()));
        }
    }

    // Pauses or carries on the voice where it is, rather than stopping it.
    fn pause(&mut self, on: bool) {
        if self.playing && self.paused != on {
            self.audio.pause(on);
            self.clock.pause(on);
        }
        self.paused = on && self.playing;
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
        self.audio.close();
        clear_voice();
    }
}

impl Chat {
    pub fn start_call(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.current else { return };
        // A call already on with this bot comes back to the front instead of starting over.
        if self.call.as_ref().is_some_and(|call| call.bot == bot) {
            return;
        }
        self.end_call(cx);
        let (audio, trouble) = Audio::new(cx);
        let hearing = cx.new(|cx| SpeechState::new(cx).input(audio.clone()));
        // Leave the live captions in SpeechState exactly as heard.
        let heard = cx.subscribe(&hearing, |chat, _, event: &SpeechEvent, cx| match event {
            SpeechEvent::Started => {
                if let Some(call) = &mut chat.call {
                    call.segment += 1;
                    // A new segment of a turn still going keeps what was known of it.
                    if !call.floor.holding() {
                        call.ear.started();
                    }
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
            trouble: trouble.map(Into::into),
            muted: false,
            started: Instant::now(),
            audio,
            playing: false,
            saying: String::new(),
            now: String::new(),
            queue: VecDeque::new(),
            reading: None,
            cut: false,
            spoke: false,
            preparing: false,
            ear: Ear::default(),
            floor: Floor::default(),
            segment: 0,
            cue: None,
            cueing: false,
            model: None,
            by_words: None,
            told: String::new(),
            clock: Clock::default(),
            cut_off: None,
            cancelling: false,
            acked: None,
            shown: None,
            yielded: false,
            _yield: None,
            paused: false,
            _finish: None,
            _floor: None,
            _cue: None,
            _model: None,
            _score: None,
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
                    // Plugging in headphones or waking the Mac stops the engine, so it's rebuilt.
                    if let Some(call) = &mut chat.call
                        && !call.audio.running()
                    {
                        call.hush();
                        call.trouble = call.audio.restart(cx).err().map(Into::into);
                    }
                    chat.call.is_some()
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        });
        // The floor is checked often, so a finished turn is answered promptly.
        let floor = cx.spawn(async move |chat, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if chat.update(cx, |chat, cx| chat.drive_floor(cx)).is_err() {
                    break;
                }
            }
        });
        let cue = self.fetch("Mm-hm.", "", cx);
        let cue = cx.spawn(async move |chat, cx| {
            let Ok(sound) = cue.await else { return };
            _ = chat.update(cx, |chat, _| {
                if let Some(call) = &mut chat.call {
                    call.cue = Some(sound.samples.iter().map(|s| s * 0.6).collect());
                }
            });
        });
        // The end-of-turn model loads off the main thread. Until it has, pauses go by words.
        let loaded = cx.background_spawn(async { smart_turn::Model::load() });
        let model = cx.spawn(async move |chat, cx| {
            let loaded = loaded.await;
            _ = chat.update(cx, |chat, cx| {
                if let Some(call) = &mut chat.call {
                    call.floor.model = loaded.is_ok();
                    (call.model, call.by_words) = match loaded {
                        Ok(model) => (Some(std::sync::Arc::new(model)), None),
                        Err(error) => (None, Some(error)),
                    };
                    cx.notify();
                }
            });
        });
        if let Some(call) = &mut self.call {
            (call._tick, call._floor, call._cue) = (Some(tick), Some(floor), Some(cue));
            call._model = Some(model);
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

    // Muted, the mic is off: nothing is heard, sent or taken as cutting in.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.muted = !call.muted;
        call.audio.listen(!call.muted);
        if call.muted {
            (call._finish, call._hold) = (None, None);
            call.floor.reset();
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
        call.note_cut_off();
        call.hush();
        call.saying.clear();
        call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        call.trouble = None;
        self.listen(cx);
        cx.notify();
    }

    fn acknowledge(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        if call.acked.is_some_and(|acked| acked.elapsed() < ACK_AGAIN) {
            return;
        }
        call.acked = Some(Instant::now());
        // Varied, as a person wouldn't say the same words every time.
        const SAYS: [&str; 5] =
            ["On it.", "Okay, one sec.", "Sure, one moment.", "Got it.", "Alright."];
        let say = SAYS[call.started.elapsed().subsec_nanos() as usize % SAYS.len()];
        self.mention(say, cx);
    }

    // Cut off with only "wait" or "hold on", the bot stops and hands the floor back out loud, as a
    // person would, instead of going quiet. A session is given when a timer asks, so a stale one
    // does nothing, and nothing is said while the user is still talking.
    fn hand_back(&mut self, session: Option<u64>, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let heard = call.hearing.read(cx).transcript();
        let stale = session.is_some_and(|session| session != call.ear.session());
        let talking = session.is_some() && (call.audio.voice_now() || !call.ear.yields(&heard));
        if call.yielded || stale || talking || !matches!(call.phase(), Phase::Listening) {
            return;
        }
        call.yielded = true;
        const SAYS: [&str; 4] = ["Yeah, go on.", "Sorry, go ahead.", "Mm-hm, go on.", "Yes?"];
        let say = SAYS[call.started.elapsed().subsec_nanos() as usize % SAYS.len()];
        call.saying += &format!("{say} ");
        call.queue.push_front(Said { text: say.into(), sound: None, upto: None });
        self.say_first(cx);
        cx.notify();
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
            (call.told, call.cut_off) = (String::new(), None);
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
                let now = call.started.elapsed();
                if act == Act::Cut {
                    call.cut = true;
                    call.note_cut_off();
                    call.hush();
                    call.saying.clear();
                    // The user has the floor now, with their first words kept.
                    call.floor.voice_on(now);
                    act = Act::Nothing;
                    call.yielded = false;
                    let session = call.ear.session();
                    call._yield = Some(cx.spawn(async move |chat, cx| {
                        cx.background_executor().timer(YIELD).await;
                        _ = chat.update(cx, |chat, cx| chat.hand_back(Some(session), cx));
                    }));
                }
                if !matches!(call.phase(), Phase::Speaking) {
                    call.floor.partial(heard, now);
                }
                match act {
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
                    Act::Nothing | Act::Cut | Act::Wait(_) => {}
                }
            }
            SpeechEvent::Final(_) if matches!(call.phase(), Phase::Speaking) => self.listen(cx),
            SpeechEvent::Final(text) => {
                call._finish = None;
                // A final segment isn't the end of the turn, unless the floor says it is.
                match call.floor.segment(call.segment, text) {
                    Some(turn) => self.send_turn(turn, cx),
                    None => self.listen(cx),
                }
            }
            SpeechEvent::Error(error) => call.trouble = Some(trouble(error).into()),
            _ => {}
        }
        cx.notify();
    }

    // The user's finished turn goes to the bot.
    fn send_turn(&mut self, turn: Turn, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.audio.clear_turn();
        {
            let Some(text) = call.ear.take(&turn.text) else {
                let back = call.cut && call.ear.yields(&turn.text);
                self.listen(cx);
                if back {
                    self.hand_back(None, cx);
                }
                return;
            };
            let open = self.open.get(&call.bot);
            // "Cancel the job" stops the work. "Stop" alone only stopped the talking.
            if turn::cancels_work(&text)
                && let Some(job) =
                    open.filter(|open| open.working).and_then(|open| open.job.as_ref())
            {
                call.cancelling = true;
                job.stop();
                return self.listen(cx);
            }
            // "How's it going?" mid-job is answered from the job itself, so it's never made up
            // and the work isn't interrupted.
            if let Some(open) = open.filter(|open| open.working)
                && progress::asks_progress(&text)
            {
                let helpers = open.lines.iter().rev().find_map(|line| match line {
                    Line::Helpers(helpers) => Some(helpers.as_slice()),
                    _ => None,
                });
                let report = progress::report(
                    &open.bot.plan,
                    helpers.unwrap_or_default(),
                    open.asking().is_some(),
                );
                let spoke = call.spoke;
                self.say_next(report, cx);
                if let Some(call) = &mut self.call {
                    call.spoke = spoke;
                }
                return;
            }
            let mut note =
                call.cut_off.take().map(|heard| prompts::cut_off(&heard)).unwrap_or_default();
            if !turn.sure {
                note += prompts::UNFINISHED;
            }
            let said =
                open.and_then(|open| open.job.as_ref()).map(|job| job.say_noting(&text, &note));
            match said {
                Some(Ok(())) => {
                    (call.waiting, call.cut, call.spoke) = (true, false, false);
                    call.told.clear();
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
        cx.notify();
    }

    // Voice edges and the floor's decisions, on a short tick. While the bot talks the mic's voice
    // is only a possible cut-in, which the words decide.
    fn drive_floor(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let speaking = matches!(call.phase(), Phase::Speaking);
        for (on, at) in call.audio.voice() {
            if speaking || call.muted {
                continue;
            }
            let since = at.saturating_duration_since(call.started);
            if !on {
                call.floor.voice_off(since);
                continue;
            }
            if !call.floor.holding() {
                call.audio.start_turn(at);
            }
            call.floor.voice_on(since);
            // The user going on stops a listening noise at once.
            if std::mem::take(&mut call.cueing) {
                call.audio.hush();
            }
        }
        if speaking {
            return;
        }
        // A reply that came while the user was mid-thought waits until they're done.
        if !call.floor.holding() && !call.queue.is_empty() && !call.cueing {
            return self.say_first(cx);
        }
        match call.floor.tick(call.started.elapsed()) {
            Decision::Finish => self.finish(cx),
            Decision::Cue => {
                if let Some(cue) = &call.cue {
                    call.cueing = call.audio.play(cue).is_some();
                }
            }
            Decision::Score(generation) => {
                // Scored off the main thread. A score for an older generation is dropped by the floor.
                let Some(model) = call.model.clone() else { return };
                let audio = call.audio.turn_audio();
                let score = cx.background_spawn(async move { model.complete(&audio) });
                call._score = Some(cx.spawn(async move |chat, cx| {
                    let score = score.await;
                    _ = chat.update(cx, |chat, cx| {
                        let Some(call) = &mut chat.call else { return };
                        match score {
                            Ok(score) => call.floor.scored(generation, score),
                            Err(error) => {
                                (call.floor.model, call.by_words) = (false, Some(error));
                                cx.notify();
                            }
                        }
                    });
                }));
            }
            Decision::Wait => {}
        }
    }

    // The turn is over: the recognizer's final words end it, or what was heard if they don't come.
    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.hearing.update(cx, |hearing, cx| hearing.stop(cx));
        call._finish = Some(cx.spawn(async move |chat, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            _ = chat.update(cx, |chat, cx| {
                let Some(call) = &mut chat.call else { return };
                if call.floor.state() == State::Ready
                    && let Some(turn) = call.floor.take()
                {
                    call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
                    chat.send_turn(turn, cx);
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
        if let Some(call) = &mut self.call
            && call.floor.send_now() == Decision::Finish
        {
            self.finish(cx);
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
            // Stopped because the user asked out loud, so it's said that the work really stopped.
            Update::Ended(Ended::Stopped) => {
                call.waiting = false;
                if std::mem::take(&mut call.cancelling) {
                    self.speak("Stopped.", cx);
                }
            }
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
                    self.say_part(rest, Some((old, earlier.len())), cx);
                }
            }
        }
        let Some(call) = &mut self.call else { return };
        let from = call.reading.filter(|(at, _)| *at == index).map_or(0, |(_, from)| from);
        let Some((to, piece)) = ready(text, from, done) else { return };
        call.reading = Some((index, to));
        if !call.cut {
            self.say_part(piece, Some((index, to)), cx);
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
        self.say_part(text, None, cx);
    }

    // A piece of a reply line, which shows in the chat once it starts being said.
    fn say_part(&mut self, text: String, upto: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let text = text.trim().to_owned();
        let Some(call) = &mut self.call else { return };
        if text.is_empty() {
            // Nothing to say here, such as code: it shows along with what's ahead of it.
            match call.queue.back_mut() {
                Some(last) if upto.is_some() => last.upto = upto,
                _ if !call.playing && !call.preparing => call.shown = upto.or(call.shown),
                _ => {}
            }
            cx.notify();
            return;
        }
        call.spoke = true;
        call.saying += &format!("{text} ");
        call.queue.push_back(Said { text, sound: None, upto });
        if matches!(call.phase(), Phase::Listening) && !call.floor.holding() {
            self.listen(cx);
            self.say_first(cx);
        } else {
            self.fetch_next(cx);
        }
        cx.notify();
    }

    // The sentence's voice: ElevenLabs if the user gave a key, else the Mac's own, which also
    // stands in when ElevenLabs fails.
    fn fetch(&self, text: &str, before: &str, cx: &mut Context<Self>) -> Task<io::Result<Sound>> {
        let (key, voice, text) = (self.voice_key.clone(), self.voice.clone(), text.to_owned());
        let before = before.to_owned();
        cx.background_spawn(async move {
            let mut trouble = None;
            if let Some(key) = key {
                match eleven(&key, &voice, &text, &before) {
                    Ok(samples) => return Ok(Sound { samples, trouble }),
                    Err(error) => trouble = Some(error.to_string()),
                }
            }
            Ok(Sound { samples: mac_voice(&text)?, trouble })
        })
    }

    // Makes the next sentence's voice while this one plays, so there's no gap between them.
    fn fetch_next(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &self.call else { return };
        let Some(next) = call.queue.front().filter(|said| said.sound.is_none()) else { return };
        let sound = self.fetch(&next.text.clone(), &call.now.clone(), cx);
        if let Some(next) = self.call.as_mut().and_then(|call| call.queue.front_mut()) {
            next.sound = Some(sound);
        }
    }

    // Says the first sentence in the queue. With nothing left, goes back to just listening.
    fn say_first(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let Some(said) = call.queue.pop_front() else {
            // Words heard over the bot are only its echo, unless the user started talking as it
            // finished: then they're kept and sent after a pause.
            let heard = call.hearing.read(cx).transcript();
            let kept = call.ear.speech_ended(&heard, &call.saying);
            // After a question, a short "yeah" is an answer to it.
            call.floor.asked = call.now.trim_end().ends_with('?');
            call.saying.clear();
            call.now.clear();
            if !kept {
                call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
            }
            // It keeps listening while the bot works, so the user can add to the job.
            self.listen(cx);
            // The user started as the bot finished: their turn has begun.
            if kept && let Some(call) = &mut self.call {
                let now = call.started.elapsed();
                call.floor.voice_on(now);
                call.floor.partial(&heard, now);
                if !call.audio.voice_now() {
                    call.floor.voice_off(now);
                }
            }
            return;
        };
        call.now = said.text.clone();
        if said.upto.is_some() {
            call.shown = said.upto;
        }
        let told = call.told.clone();
        let sound = match said.sound {
            Some(sound) => sound,
            None => self.fetch(&said.text, &told, cx),
        };
        let Some(call) = &mut self.call else { return };
        call.preparing = true;
        // Cutting in drops this task, so a late sound is never played.
        call._voice = Some(cx.spawn(async move |chat, cx| {
            let sound = sound.await;
            let heard = chat.update(cx, |chat, cx| chat.play(sound, cx)).ok().flatten();
            if let Some(heard) = heard {
                _ = heard.recv().await;
            }
            _ = chat.update(cx, |chat, cx| {
                if let Some(call) = chat.call.as_mut().filter(|call| call.playing) {
                    call.told += &format!("{} ", call.now);
                    call.playing = false;
                }
                chat.say_first(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    // Plays a sentence's voice, and resolves once it has been heard.
    fn play(
        &mut self,
        sound: io::Result<Sound>,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<()>> {
        let call = self.call.as_mut()?;
        call.preparing = false;
        let bot = call.bot;
        let problem = match &sound {
            Ok(Sound { trouble: Some(trouble), .. }) => {
                Some(format!("ElevenLabs didn't answer ({trouble}), so the Mac's voice read that."))
            }
            Err(error) => Some(format!("The bot's voice didn't work ({error}).")),
            Ok(_) => None,
        };
        if let Some(problem) = problem
            && let Some(open) = self.open.get_mut(&bot)
        {
            open.problem = Some(problem.into());
        }
        let call = self.call.as_mut()?;
        let samples = sound.ok()?.samples;
        let heard = call.audio.play(&samples)?;
        call.playing = true;
        call.clock = Clock::start(Duration::from_secs_f32(samples.len() as f32 / RATE as f32));
        // A voice that's ready while the user may be cutting in waits paused.
        if call.ear.held() {
            call.pause(true);
        }
        self.fetch_next(cx);
        cx.notify();
        Some(heard)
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
        let (key, voice) = (key.clone(), self.voice.clone());
        let saved = self.change_keys(cx, |keys| {
            keys.set("voice_key", Some(key));
            keys.set("voice", Some(voice));
        });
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
        let deleted = self.change_keys(cx, |keys| keys.set("voice_key", None));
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

// The Mac's own voice for the text, made into a private file, read back and deleted at once.
fn mac_voice(text: &str) -> io::Result<Vec<f32>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let file = voice_folder()?.join(format!("mac-{}.wav", NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut say = Command::new("/usr/bin/say")
        .args(["-f", "-", "--file-format=WAVE", &format!("--data-format=LEI16@{RATE}"), "-o"])
        .arg(&file)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = say.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    let said = say.wait()?;
    let sound = fs::read(&file);
    _ = fs::remove_file(&file);
    if !said.success() {
        return Err(io::Error::other("the Mac's voice didn't work"));
    }
    Ok(samples(wave(&sound?)))
}

// The sound inside a WAVE file, past its header and any other chunks.
fn wave(file: &[u8]) -> &[u8] {
    let mut at = 12;
    while let Some(head) = file.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = at + 8;
        if &head[..4] == b"data" {
            return &file[body..(body + size).min(file.len())];
        }
        at = body + size + size % 2;
    }
    &[]
}

// 16-bit little-endian sound as the engine's samples.
fn samples(pcm: &[u8]) -> Vec<f32> {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| f32::from(i16::from_le_bytes(pair)) / 32_768.)
        .collect()
}

// The Mac's voice is read back from its file at once. Anything a crash left is cleared here, at
// the call's end and at the next start.
pub fn clear_voice() {
    _ = home().map(|home| fs::remove_dir_all(home.join("voice")));
}

fn voice_folder() -> io::Result<PathBuf> {
    let folder = home()?.join("voice");
    fs::create_dir_all(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    Ok(folder)
}

// Turns a sentence into speech with ElevenLabs, as raw sound that never touches the disk. What
// was just said goes along, so the sentence carries on in the same tone instead of starting cold.
fn eleven(key: &str, voice: &str, text: &str, before: &str) -> io::Result<Vec<f32>> {
    let path = format!("text-to-speech/{voice}?output_format=pcm_{RATE}");
    let mut error = None;
    for (n, model) in MODELS.iter().enumerate() {
        if n == 0 && PLAIN_VOICE.load(Ordering::Relaxed) {
            continue;
        }
        let body = speech_request(model, text, before);
        match ask_eleven(key, &path, Some(&body)) {
            Ok(pcm) => return Ok(samples(&pcm)),
            Err(failed) => {
                if n == 0 {
                    PLAIN_VOICE.store(true, Ordering::Relaxed);
                }
                error = Some(failed);
            }
        }
    }
    Err(error.unwrap_or_else(|| io::Error::other("no voice model")))
}

// A little less stable than ElevenLabs' default, so it sounds less read out.
fn speech_request(model: &str, text: &str, before: &str) -> String {
    let mut body = serde_json::json!({
        "text": text,
        "model_id": model,
        "voice_settings": { "stability": 0.4, "similarity_boost": 0.8 },
    });
    let before = tail(before, 300);
    if !before.is_empty() {
        body["previous_text"] = before.into();
    }
    body.to_string()
}

// The last few hundred characters, starting at a word.
fn tail(text: &str, keep: usize) -> &str {
    let text = text.trim();
    let Some((at, _)) = text.char_indices().rev().nth(keep) else { return text };
    let cut = &text[at..];
    if text[..at].ends_with(' ') { cut } else { cut.split_once(' ').map_or("", |(_, rest)| rest) }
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
    use super::{ready, refusal, samples, speech_request, spoken, tail, voice_name, wave};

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
    fn a_sentence_goes_with_what_was_just_said() {
        let body: serde_json::Value =
            serde_json::from_str(&speech_request("eleven_v4_turbo", "Done.", "I sorted them."))
                .unwrap();
        assert_eq!(body["previous_text"], "I sorted them.");
        assert_eq!(body["voice_settings"]["stability"], 0.4);
        let first: serde_json::Value =
            serde_json::from_str(&speech_request("eleven_v4_turbo", "Hi.", "  ")).unwrap();
        assert!(first.get("previous_text").is_none());
        assert_eq!(tail("one two three four", 9), "three four");
        assert_eq!(tail("short", 300), "short");
        assert_eq!(tail("héllo wörld ünïcode", 7), "ünïcode");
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
    fn the_macs_voice_is_read_past_its_header() {
        let mut file = b"RIFF\0\0\0\0WAVEfmt \x02\0\0\0ab".to_vec();
        // An odd-sized chunk is padded, as `say` writes them.
        file.extend(b"FLLR\x01\0\0\0x\0data\x04\0\0\0\x00\x40\x00\xc0");
        assert_eq!(samples(wave(&file)), [0.5, -0.5]);
        assert!(wave(b"RIFF\0\0\0\0WAVE").is_empty());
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
