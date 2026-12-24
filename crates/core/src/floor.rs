//! The user's turn on a call: whether they're still holding the floor while they think, or have
//! handed it over. Silence and the recognizer finishing a segment are only evidence; the turn ends
//! when this says so. Pure, with time passed in, so tests run on a fake clock.

use std::collections::VecDeque;
use std::time::Duration;

use crate::turn;

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

// Silence before the end-of-turn model is asked, so a breath between words isn't a candidate.
pub const SCORE_AFTER: Duration = ms(150);
// The least silence before any commit: an explicit "go ahead", or a sure finish.
pub const QUICK: Duration = ms(350);
// The model's score at or above which the turn is taken as finished, and below which as unfinished.
// Uncalibrated priors: docs/voice-engine.md records what they're based on and how to measure them.
pub const SURE: f32 = 0.85;
pub const DONE: f32 = 0.5;
// A thought that sounds unfinished is waited on this long, then sent marked as maybe unfinished,
// so nobody is trapped listening.
pub const LIMIT: Duration = ms(4500);
// A request that starts work waits at least this long, finished or not: starting on half a
// request costs more than a slower answer, and a restriction often follows ("but only…").
pub const WORK: Duration = ms(1500);
// Without the model, word-based waits, slower on purpose since they can't hear intonation.
pub const PLAIN: Duration = ms(1400);
pub const PLAIN_UNFINISHED: Duration = ms(3000);
// One quiet "mm-hm" at most per turn, only this far into a held pause, and not again for a while.
pub const CUE_AT: Duration = ms(2200);
pub const CUE_AGAIN: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Speaking,
    // Silent, not yet decided.
    Pause,
    // Silent, and it sounds unfinished: keep listening.
    Holding,
    // Decided: waiting for the recognizer's final words.
    Ready,
    Committed,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Wait,
    // Run the end-of-turn model on this generation's audio.
    Score(u64),
    // Ask the recognizer for its final words. The turn ends when they come, unless the user
    // speaks first.
    Finish,
    // A quiet listening noise, without ending or clearing the turn.
    Cue,
}

// The finished turn. `sure` is false when the wait ran out on a thought that sounded unfinished.
#[derive(Debug, PartialEq)]
pub struct Turn {
    pub text: String,
    pub sure: bool,
    pub answering: bool,
}

// The user's own pauses within a thought this call, so a slow thinker isn't cut off and a fast
// one isn't kept waiting. Timing only: no audio, no words.
#[derive(Default)]
pub struct Cadence {
    pauses: VecDeque<Duration>,
}

impl Cadence {
    const KEEP: usize = 24;
    const PRIOR: Duration = ms(800);

    fn observe(&mut self, pause: Duration) {
        // Shorter is a gap between words, longer than the limit isn't a pause within a thought.
        if pause < ms(250) || pause > LIMIT {
            return;
        }
        if self.pauses.len() == Self::KEEP {
            self.pauses.pop_front();
        }
        self.pauses.push_back(pause);
    }

    // A long pause for this user: the 90th percentile of their pauses, pulled towards a prior
    // until there are a few, so one odd pause doesn't swing it.
    pub fn long(&self) -> Duration {
        let mut sorted: Vec<_> = self.pauses.iter().copied().collect();
        sorted.sort();
        let Some(&q90) = sorted.get(sorted.len() * 9 / 10).or(sorted.last()) else {
            return Self::PRIOR;
        };
        let weight = sorted.len() as f32 / (sorted.len() as f32 + 4.);
        Self::PRIOR.mul_f32(1. - weight) + q90.mul_f32(weight)
    }
}

pub struct Floor {
    state: State,
    // Bumped on every bit of voice, so a score or timer from before it never ends the turn.
    generation: u64,
    // The recognizer's finished segments of this turn, by its session, and the one in progress.
    segments: Vec<(u64, String)>,
    live: String,
    // A second reading of the whole pause. Keep the live segments for resumed speech.
    checked: Option<String>,
    voice_seen: bool,
    // The voice is on right now.
    talking: bool,
    voice_end: Option<Duration>,
    heard_at: Option<Duration>,
    score: Option<(u64, f32)>,
    scoring: Option<u64>,
    finishing: Option<u64>,
    // Whether the turn being finished sounded finished, rather than ran out of patience.
    finishing_sure: bool,
    // Recognizer sessions up to this one belong to sent turns, so their late finals are dropped.
    done_through: u64,
    cued: Option<Duration>,
    cued_this_turn: bool,
    // The bot's last turn ended on a question, so "yeah" is an answer.
    pub asked: bool,
    // An end-of-turn model is available.
    pub model: bool,
    // The user's own setting: above 1 waits longer, below 1 shorter.
    pub patience: f32,
    pub cadence: Cadence,
}

impl Default for Floor {
    fn default() -> Self {
        Floor {
            state: State::Idle,
            generation: 0,
            segments: Vec::new(),
            live: String::new(),
            checked: None,
            voice_seen: false,
            talking: false,
            voice_end: None,
            heard_at: None,
            score: None,
            scoring: None,
            finishing: None,
            finishing_sure: true,
            done_through: 0,
            cued: None,
            cued_this_turn: false,
            asked: false,
            model: false,
            patience: 1.,
            cadence: Cadence::default(),
        }
    }
}

impl Floor {
    pub fn state(&self) -> State {
        self.state
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    // Everything said this turn, finished segments and the one in progress.
    pub fn text(&self) -> String {
        self.checked.clone().unwrap_or_else(|| self.captions())
    }

    pub fn captions(&self) -> String {
        let all = self.segments.iter().map(|(_, text)| text.as_str()).chain([self.live.as_str()]);
        all.map(str::trim).filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
    }

    pub fn paused_for(&self, now: Duration) -> Option<Duration> {
        if !matches!(self.state, State::Pause | State::Holding) {
            return None;
        }
        Some(now.saturating_sub(self.voice_end.or(self.heard_at)?))
    }

    pub fn checked(&self) -> bool {
        self.checked.is_some()
    }

    pub fn revise(&mut self, generation: u64, text: String) {
        if generation == self.generation
            && matches!(self.state, State::Pause | State::Holding)
            && !text.trim().is_empty()
        {
            self.checked = Some(text);
        }
    }

    pub fn holding(&self) -> bool {
        matches!(self.state, State::Speaking | State::Pause | State::Holding | State::Ready)
    }

    // Voice started. Any decision in flight is now stale.
    pub fn voice_on(&mut self, at: Duration) {
        self.generation += 1;
        self.checked = None;
        (self.score, self.scoring, self.finishing) = (None, None, None);
        match self.state {
            State::Pause | State::Holding | State::Ready => {
                if let Some(end) = self.voice_end {
                    self.cadence.observe(at.saturating_sub(end));
                }
            }
            State::Idle | State::Committed => {
                self.cued_this_turn = false;
                self.voice_end = None;
            }
            State::Speaking => {}
        }
        (self.state, self.voice_seen, self.talking) = (State::Speaking, true, true);
    }

    pub fn voice_off(&mut self, at: Duration) {
        (self.voice_end, self.talking) = (Some(at), false);
        if self.state == State::Speaking {
            self.state = State::Pause;
        }
    }

    // The recognizer's words so far in this segment. They replace the last guess.
    pub fn partial(&mut self, text: &str, at: Duration) {
        if text == self.live {
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        self.live = text.to_owned();
        self.heard_at = Some(at);
        // Words without voice means the voice detector missed quiet speech: go by the words.
        if !self.voice_seen && self.state != State::Ready {
            self.generation += 1;
            (self.checked, self.score, self.scoring) = (None, None, None);
            self.state = State::Pause;
        }
    }

    // A segment's final words. They end the turn only if it was decided and no voice came since.
    pub fn segment(&mut self, session: u64, text: &str) -> Option<Turn> {
        if session <= self.done_through {
            return None;
        }
        // An empty final doesn't erase what the recognizer had already shown.
        let text = if text.trim().is_empty() { self.live.clone() } else { text.to_owned() };
        let text = text.as_str();
        match self.segments.iter_mut().find(|(id, _)| *id == session) {
            Some(segment) => segment.1 = text.to_owned(),
            None => self.segments.push((session, text.to_owned())),
        }
        self.live.clear();
        let ready = self.state == State::Ready && self.finishing == Some(self.generation);
        if ready && self.text().is_empty() {
            self.state = State::Idle;
            return None;
        }
        ready.then(|| self.commit(self.finishing_sure))
    }

    // The model's answer for a generation. A late answer for an older one is dropped.
    pub fn scored(&mut self, generation: u64, complete: f32) {
        if generation == self.generation {
            self.score = Some((generation, complete));
        }
    }

    // The user pressed Send now or said "go ahead" after a long pause.
    pub fn send_now(&mut self) -> Decision {
        if self.text().is_empty() {
            return Decision::Wait;
        }
        (self.state, self.finishing, self.finishing_sure) =
            (State::Ready, Some(self.generation), true);
        Decision::Finish
    }

    // The turn ends with what was heard, without the recognizer's final: when it never came.
    pub fn take(&mut self) -> Option<Turn> {
        (!self.text().is_empty()).then(|| self.commit(self.finishing_sure))
    }

    fn commit(&mut self, sure: bool) -> Turn {
        let text = self.text();
        // Sent while the user was still talking: what they say next is already a new turn.
        self.state = if self.talking { State::Speaking } else { State::Committed };
        self.done_through =
            self.segments.iter().map(|(id, _)| *id).max().unwrap_or(0).max(self.done_through);
        self.segments.clear();
        self.live.clear();
        (self.voice_seen, self.voice_end, self.heard_at) = (self.talking, None, None);
        (self.score, self.scoring, self.finishing) = (None, None, None);
        self.checked = None;
        Turn { text, sure, answering: std::mem::take(&mut self.asked) }
    }

    // Mute, hang-up or another bot: nothing pending survives.
    pub fn reset(&mut self) {
        let (cadence, patience, model) =
            (std::mem::take(&mut self.cadence), self.patience, self.model);
        *self =
            Floor { generation: self.generation + 1, cadence, patience, model, ..Floor::default() };
    }

    // What to do now. Called on a short tick and after every event.
    pub fn tick(&mut self, now: Duration) -> Decision {
        self.tick_while_reviewing(now, false)
    }

    pub fn tick_while_reviewing(&mut self, now: Duration, pending: bool) -> Decision {
        let Some(silence) = self.paused_for(now) else { return Decision::Wait };
        let text = self.text();
        if text.is_empty() && !pending {
            // A cough or a noise, and nothing said: back to waiting for the user.
            if silence > ms(1000) {
                let asked = self.asked;
                self.reset();
                self.asked = asked;
            }
            return Decision::Wait;
        }
        let generation = self.generation;
        if self.model
            && self.score.is_none()
            && self.scoring != Some(generation)
            && silence >= SCORE_AFTER
        {
            self.scoring = Some(generation);
            return Decision::Score(generation);
        }
        // The two models can run in parallel, but the words can change the decision.
        if pending {
            return Decision::Wait;
        }
        let complete = self.score.map(|(_, score)| score);
        let need = self.needed(&text, complete);
        if silence >= need {
            // Reaching the limit means it was waited on as long as is fair, not that it sounded done.
            let sure = need < self.limit();
            (self.state, self.finishing, self.finishing_sure) =
                (State::Ready, Some(generation), sure);
            return Decision::Finish;
        }
        let unfinished = need >= self.limit() || complete.is_some_and(|score| score < DONE);
        if unfinished {
            self.state = State::Holding;
            let rested = self.cued.is_none_or(|cued| now.saturating_sub(cued) >= CUE_AGAIN);
            if silence >= CUE_AT && !self.cued_this_turn && rested {
                (self.cued, self.cued_this_turn) = (Some(now), true);
                return Decision::Cue;
            }
        }
        Decision::Wait
    }

    fn limit(&self) -> Duration {
        let limit = if self.model { LIMIT } else { PLAIN_UNFINISHED };
        limit.mul_f32(self.patience).max(self.cadence.long() + ms(1500))
    }

    // How much silence this turn needs before it's taken as finished.
    fn needed(&self, text: &str, complete: Option<f32>) -> Duration {
        if yields(text) || (self.asked && answers(text)) {
            return QUICK;
        }
        let long = (self.cadence.long() + ms(400)).mul_f32(self.patience);
        let least = if starts_work(text) {
            WORK.mul_f32(self.patience).max(long)
        } else {
            QUICK.max(long / 3)
        };
        match complete {
            Some(score) if score >= SURE => least,
            Some(score) if score >= DONE => least.max(long.clamp(ms(1500), ms(2500))),
            Some(_) => self.limit(),
            // No model: only the words to go on, so patient, and never shorter than the user's pauses.
            None if turn::pause_for(text) == turn::LONG => self.limit(),
            None => PLAIN.mul_f32(self.patience).max(least).max(long),
        }
    }
}

fn last_words(text: &str, count: usize) -> String {
    let all: Vec<_> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    all[all.len().saturating_sub(count)..].join(" ")
}

// Asks for work to be done, not just talked about.
fn starts_work(text: &str) -> bool {
    const WORK: &[&str] = &[
        "review",
        "check",
        "fix",
        "make",
        "create",
        "write",
        "rename",
        "move",
        "delete",
        "send",
        "change",
        "edit",
        "update",
        "build",
        "add",
        "remove",
        "sort",
        "organize",
        "organise",
        "run",
        "research",
        "draft",
        "report",
        "summarize",
        "summarise",
        "clean",
        "copy",
        "merge",
    ];
    last_words(text, 99).split(' ').any(|word| WORK.contains(&word))
}

// The user handing the turn over in so many words.
fn yields(text: &str) -> bool {
    const YIELDS: &[&str] = &[
        "go ahead",
        "that's it",
        "that's all",
        "over to you",
        "your turn",
        "you can start",
        "what do you think",
        "go for it",
        "that's everything",
    ];
    let tail = format!(" {}", last_words(text, 4));
    YIELDS.iter().any(|cue| tail.ends_with(&format!(" {cue}")))
}

// A short answer to the bot's question.
fn answers(text: &str) -> bool {
    const ANSWERS: &[&str] = &[
        "yes", "yeah", "yep", "yup", "no", "nope", "nah", "sure", "ok", "okay", "alright", "right",
        "please", "both", "neither", "do", "it", "go", "ahead", "that", "one", "the", "first",
        "second", "not", "now", "thanks", "thank", "you", "sounds", "good", "fine", "perfect",
    ];
    let all = last_words(text, 99);
    let words: Vec<_> = all.split(' ').collect();
    words.len() <= 4 && words.iter().all(|word| ANSWERS.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    // A scripted turn: words with when they were said, and silences. The fake recognizer shows
    // each word as a partial at once and finishes when asked, the fake model answers with the
    // given score, and `commits` lists what was sent and when.
    enum Step {
        Say(&'static str),
        Quiet(u64),
    }
    use Step::{Quiet, Say};

    struct Run {
        commits: Vec<(Duration, Turn)>,
        cues: usize,
    }

    fn run(script: &[Step], model: Option<&dyn Fn(&str) -> f32>, floor: &mut Floor) -> Run {
        floor.model = model.is_some();
        let (mut now, mut said, mut session) = (Duration::ZERO, String::new(), 1);
        let mut out = Run { commits: Vec::new(), cues: 0 };
        let step = |floor: &mut Floor,
                    now: Duration,
                    said: &mut String,
                    session: &mut u64,
                    out: &mut Run| {
            match floor.tick(now) {
                Decision::Score(generation) => {
                    floor.scored(generation, model.unwrap()(&floor.text()))
                }
                Decision::Finish => {
                    if let Some(turn) = floor.segment(*session, &std::mem::take(said)) {
                        out.commits.push((now, turn));
                    }
                    *session += 1;
                }
                Decision::Cue => out.cues += 1,
                Decision::Wait => {}
            }
        };
        for part in script {
            match part {
                Say(words) => {
                    floor.voice_on(now);
                    for word in words.split(' ') {
                        now += ms(280);
                        said.push_str(word);
                        said.push(' ');
                        floor.partial(said.trim(), now);
                    }
                    floor.voice_off(now);
                }
                Quiet(length) => {
                    for _ in 0..length / 50 {
                        now += ms(50);
                        step(floor, now, &mut said, &mut session, &mut out);
                    }
                }
            }
        }
        out
    }

    // A stand-in for the model on these scripts: sure on full sentences, unsure on ones that trail.
    fn fake_model(text: &str) -> f32 {
        let text = text.trim();
        if text.ends_with('?') || text.ends_with('.') || yields(text) || answers(text) {
            0.95
        } else if turn::pause_for(text) == turn::LONG {
            0.1
        } else {
            0.6
        }
    }

    // The baseline from #39: send once the silence reaches pause_for of the words so far.
    fn baseline(script: &[Step]) -> Vec<String> {
        let (mut sent, mut said, mut quiet) = (Vec::new(), String::new(), Duration::ZERO);
        for part in script {
            match part {
                Say(words) => {
                    said = format!("{said} {words}").trim().to_owned();
                    quiet = Duration::ZERO;
                }
                Quiet(length) => {
                    quiet += ms(*length);
                    if !said.is_empty() && quiet >= turn::pause_for(&said) {
                        sent.push(std::mem::take(&mut said));
                    }
                }
            }
        }
        sent
    }

    fn texts(run: &Run) -> Vec<&str> {
        run.commits.iter().map(|(_, turn)| turn.text.as_str()).collect()
    }

    #[test]
    fn revised_words_are_only_good_for_one_pause() {
        let mut floor = Floor { model: true, ..Floor::default() };
        floor.voice_on(ms(0));
        floor.partial("can you in bend", ms(420));
        floor.voice_off(ms(500));
        let first = floor.generation();
        assert_eq!(floor.tick_while_reviewing(ms(800), true), Decision::Score(first));
        floor.scored(first, 0.99);
        assert_eq!(floor.tick_while_reviewing(ms(1100), true), Decision::Wait);
        floor.revise(first, "Can you invent".into());
        assert_eq!(floor.text(), "Can you invent");
        floor.voice_on(ms(1200));
        floor.voice_off(ms(1600));
        floor.revise(first, "stale".into());
        assert_eq!(floor.text(), "can you in bend");
        floor.revise(floor.generation(), "Can you improve it?".into());
        floor.send_now();
        assert_eq!(floor.take().unwrap().text, "Can you improve it?");
        assert!(floor.take().is_none());
    }

    #[test]
    fn a_missed_caption_can_be_recovered_but_never_after_mute() {
        let mut floor = Floor { asked: true, ..Floor::default() };
        floor.voice_on(ms(0));
        floor.voice_off(ms(400));
        let generation = floor.generation();
        floor.revise(generation, "No.".into());
        assert_eq!(floor.tick(ms(800)), Decision::Finish);
        assert!(floor.take().unwrap().answering);
        floor.reset();
        floor.revise(generation, "No.".into());
        assert!(floor.text().is_empty());
    }

    #[test]
    fn soft_words_after_a_pause_invalidate_an_old_review() {
        let mut floor = Floor::default();
        floor.partial("check", ms(300));
        floor.revise(floor.generation(), "Check.".into());
        floor.partial("check the app", ms(600));
        assert_eq!(floor.text(), "check the app");
        assert_eq!(floor.paused_for(ms(630)), Some(ms(30)));
    }

    #[test]
    fn a_clear_question_is_answered_promptly() {
        let script = [Say("Can you tell me what you think about this code?"), Quiet(3000)];
        let done = run(&script, Some(&fake_model), &mut Floor::default());
        assert_eq!(texts(&done), ["Can you tell me what you think about this code?"]);
        let spoken_end = ms(280 * 10);
        assert!(done.commits[0].0 - spoken_end <= ms(800), "{:?}", done.commits[0].0 - spoken_end);
    }

    #[test]
    fn a_restriction_after_a_pause_is_part_of_the_same_request() {
        let script = [
            Say("I want you to review the code"),
            Quiet(1200),
            Say("but wait, only the authentication module."),
            Quiet(3000),
        ];
        let done = run(&script, Some(&fake_model), &mut Floor::default());
        assert_eq!(
            texts(&done),
            ["I want you to review the code but wait, only the authentication module."]
        );
        // The timer from #39 sent the first half on its own.
        assert_eq!(baseline(&script).len(), 2);
    }

    #[test]
    fn a_thought_spoken_in_pieces_is_kept_together() {
        let script = [
            Say("So, the thing I was talking about"),
            Quiet(2000),
            Say("is the voice engine"),
            Quiet(1300),
            Say("and how it handles pauses."),
            Quiet(3000),
        ];
        let done = run(&script, Some(&fake_model), &mut Floor::default());
        assert_eq!(texts(&done).len(), 1, "{:?}", texts(&done));
        assert!(baseline(&script).len() > 1);
    }

    #[test]
    fn a_hesitation_is_waited_on_with_at_most_one_quiet_cue() {
        let script = [
            Say("I was thinking, uh"),
            Quiet(2500),
            Say("maybe we should just do GitHub first."),
            Quiet(3000),
        ];
        let done = run(&script, Some(&fake_model), &mut Floor::default());
        assert_eq!(texts(&done), ["I was thinking, uh maybe we should just do GitHub first."]);
        assert!(done.cues <= 1);
    }

    #[test]
    fn nobody_is_left_waiting_forever_and_a_run_out_turn_says_so() {
        let mut floor = Floor::default();
        let done =
            run(&[Say("so I was thinking about the"), Quiet(8000)], Some(&fake_model), &mut floor);
        assert_eq!(texts(&done), ["so I was thinking about the"]);
        assert!(!done.commits[0].1.sure);
        assert!(done.commits[0].0 <= ms(280 * 6) + LIMIT + ms(500));
    }

    #[test]
    fn go_ahead_hands_over_at_once_and_send_now_always_works() {
        let script = [
            Say("So I want to rename the receipts with"),
            Quiet(3000),
            Say("go ahead"),
            Quiet(1000),
        ];
        let done = run(&script, Some(&fake_model), &mut Floor::default());
        assert_eq!(texts(&done), ["So I want to rename the receipts with go ahead"]);
        assert!(done.commits[0].0 <= ms(280 * 10 + 3000) + QUICK + ms(100));

        let mut floor = Floor::default();
        floor.voice_on(ms(0));
        floor.partial("rename the", ms(300));
        assert_eq!(floor.send_now(), Decision::Finish);
        assert_eq!(floor.segment(1, "rename the").unwrap().text, "rename the");
    }

    #[test]
    fn yeah_answers_the_bots_question_quickly() {
        let mut floor = Floor { asked: true, ..Floor::default() };
        let done = run(&[Say("yeah"), Quiet(2000)], None, &mut floor);
        assert_eq!(texts(&done), ["yeah"]);
        assert!(done.commits[0].0 <= ms(280) + QUICK + ms(50));
    }

    #[test]
    fn a_slow_speaker_is_learned_and_not_cut_off() {
        let mut floor = Floor::default();
        // Earlier this call they paused about 1.6 s inside thoughts.
        for at in 0..6 {
            let start = Duration::from_secs(10 * at);
            floor.voice_on(start);
            floor.partial("and then", start + ms(300));
            floor.voice_off(start + ms(500));
            floor.voice_on(start + ms(2100));
            floor.voice_off(start + ms(2600));
            floor.take();
        }
        assert!(floor.cadence.long() > ms(1200));
        let script =
            [Say("What changed in the"), Quiet(1700), Say("invoices folder?"), Quiet(4000)];
        let done = run(&script, None, &mut floor);
        assert_eq!(texts(&done).len(), 1, "{:?}", texts(&done));
    }

    #[test]
    fn a_late_score_or_final_never_ends_a_turn_the_user_went_on_with() {
        let mut floor = Floor { model: true, ..Floor::default() };
        floor.voice_on(ms(0));
        floor.partial("make a report", ms(600));
        floor.voice_off(ms(700));
        let Decision::Score(old) = floor.tick(ms(900)) else { panic!() };
        floor.voice_on(ms(1000));
        floor.scored(old, 0.99);
        assert_eq!(floor.tick(ms(1100)), Decision::Wait);
        // Decided, then the user spoke before the final words came: the final is only a segment.
        floor.voice_off(ms(1400));
        let Decision::Score(new) = floor.tick(ms(1600)) else { panic!() };
        floor.scored(new, 0.99);
        // "Make" starts work, so even a sure finish waits for a restriction that may follow.
        assert_eq!(floor.tick(ms(2100)), Decision::Wait);
        assert_eq!(floor.tick(ms(2900)), Decision::Finish);
        floor.voice_on(ms(2950));
        assert_eq!(floor.segment(1, "make a report"), None);
        floor.partial("actually do not send it anywhere", ms(3000));
        floor.voice_off(ms(3100));
        floor.send_now();
        let turn = floor.segment(2, "actually do not send it anywhere").unwrap();
        assert_eq!(turn.text, "make a report actually do not send it anywhere");
        // One turn, once, and a late copy of its final doesn't leak into the next.
        assert_eq!(floor.segment(2, "actually do not send it anywhere"), None);
        assert!(floor.text().is_empty());
    }

    #[test]
    fn a_revised_final_replaces_its_segment_without_doubling_words() {
        let mut floor = Floor::default();
        floor.voice_on(ms(0));
        floor.partial("rename the four", ms(400));
        assert_eq!(floor.segment(1, "rename the for"), None);
        assert_eq!(floor.segment(1, "rename the four"), None);
        floor.partial("receipts", ms(900));
        assert_eq!(floor.text(), "rename the four receipts");
    }

    #[test]
    fn mute_or_hang_up_drops_the_turn_but_keeps_the_pace() {
        let mut floor = Floor::default();
        floor.voice_on(ms(0));
        floor.partial("delete the", ms(300));
        floor.voice_off(ms(400));
        floor.voice_on(ms(1600));
        let generation = floor.generation();
        floor.reset();
        assert!(floor.text().is_empty() && floor.state() == State::Idle);
        floor.scored(generation, 0.99);
        assert_eq!(floor.tick(ms(5000)), Decision::Wait);
        assert!(floor.cadence.long() > Cadence::PRIOR);
    }

    // Events in a shuffled order, stale scores and late finals included: a turn never ends while
    // the voice is on or within QUICK of it stopping, never ends empty, and each heard piece is
    // sent at most once.
    #[test]
    fn shuffled_events_never_end_a_turn_early_or_twice() {
        let mut seed = 11u64;
        let mut roll = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let lines = ["make a report", "but only", "go ahead", "", "yeah", "um and"];
        let mut floor = Floor::default();
        let (mut now, mut voice, mut off_at, mut session) =
            (Duration::ZERO, false, Duration::ZERO, 1);
        let (mut sent, mut fresh) = (0, false);
        let check = |turn: Option<Turn>, fresh: &mut bool, sent: &mut u32| {
            if let Some(turn) = turn {
                assert!(!turn.text.is_empty());
                assert!(std::mem::take(fresh), "sent twice without anything new heard");
                *sent += 1;
            }
        };
        for _ in 0..20000 {
            now += ms(10 + roll(400));
            let line = lines[roll(lines.len() as u64) as usize];
            match roll(9) {
                0 if !voice => (voice, _) = (true, floor.voice_on(now)),
                1 if voice => (voice, off_at, _) = (false, now, floor.voice_off(now)),
                2 if voice && !line.is_empty() => (fresh, _) = (true, floor.partial(line, now)),
                3 => {
                    fresh |= !line.is_empty();
                    check(floor.segment(session, line), &mut fresh, &mut sent);
                    session += 1;
                }
                4 => floor.scored(floor.generation() - roll(2), roll(100) as f32 / 100.),
                // Mute resets the voice detector too, as the app does.
                5 if roll(20) == 0 => (voice, _) = (false, floor.reset()),
                6 if roll(10) == 0 => _ = floor.send_now(),
                _ => {
                    floor.model = roll(3) > 0;
                    if floor.tick(now) == Decision::Finish && floor.state() == State::Ready {
                        let explicit =
                            floor.text().split(' ').any(|word| word == "ahead" || word == "yeah");
                        assert!(!voice, "decided while the user was talking");
                        assert!(explicit || now - off_at >= QUICK || off_at == Duration::ZERO);
                        // The recognizer's final usually follows soon.
                        if roll(2) == 0 {
                            check(floor.segment(session, ""), &mut fresh, &mut sent);
                            session += 1;
                        }
                    }
                }
            }
        }
        assert!(sent > 200, "only {sent} turns were exercised");
    }

    // The examples run against the #39 timer and this policy, for docs/voice-engine.md.
    #[test]
    fn baseline_against_the_new_policy() {
        let scripts: Vec<(&str, Vec<Step>)> = vec![
            (
                "restriction",
                vec![
                    Say("Review the changes I made today"),
                    Quiet(1100),
                    Say("but only look at authentication, don't modify anything."),
                    Quiet(3000),
                ],
            ),
            (
                "in pieces",
                vec![
                    Say("So, the thing I was talking about"),
                    Quiet(2000),
                    Say("is the voice engine"),
                    Quiet(1300),
                    Say("and how it handles pauses."),
                    Quiet(3000),
                ],
            ),
            (
                "correction",
                vec![
                    Say("Make a report."),
                    Quiet(1500),
                    Say("Actually, do not send it anywhere."),
                    Quiet(3000),
                ],
            ),
            (
                "hesitation",
                vec![
                    Say("I was thinking, uh"),
                    Quiet(2500),
                    Say("maybe we should just do GitHub first."),
                    Quiet(3000),
                ],
            ),
            (
                "review",
                vec![
                    Say("I want you to review the code"),
                    Quiet(1200),
                    Say("but wait, only the authentication module."),
                    Quiet(3000),
                ],
            ),
        ];
        let mut early = (0, 0);
        for (name, script) in &scripts {
            let old = baseline(script).len() - 1;
            let new = texts(&run(script, Some(&fake_model), &mut Floor::default())).len() - 1;
            println!("{name}: #39 split it {old} times, now {new}");
            early = (early.0 + old, early.1 + new);
        }
        println!("early sends over {} scripts: #39 {}, now {}", scripts.len(), early.0, early.1);
        assert!(early.1 < early.0);
    }
}
