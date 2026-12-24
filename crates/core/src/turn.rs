//! Turn-taking on a call: when the user has finished talking, and whether words heard while the
//! bot talks are its own echo, a nod, a stop or the user taking a turn. Pure, so no mic in tests.

use std::time::Duration;

// How long a pause ends a turn: a short finished turn, a longer finished one, and one that
// sounds unfinished ("and", "um", a list). The longest is also the cap.
pub const SHORT: Duration = Duration::from_millis(600);
pub const DONE: Duration = Duration::from_millis(900);
pub const LONG: Duration = Duration::from_millis(1600);
// How long the voice stays paused for one unclear word before it carries on.
pub const HOLD: Duration = Duration::from_millis(800);

// Short words that always mean the user wants the bot to stop talking.
const STOP: &[&str] = &[
    "stop", "wait", "no", "nope", "actually", "hold", "hang", "pause", "quiet", "shush", "enough",
    "cancel", "sorry", "hey",
];
// With a stop word, these still only ask the bot to hold on: "hold on", "one sec", "give me a moment".
const HOLDING: &[&str] = &[
    "on", "a", "sec", "second", "moment", "minute", "me", "give", "one", "just", "please", "uh",
    "um", "oh",
];
const FILLERS: &[&str] = &["a", "me", "just", "please", "uh", "um", "oh", "on", "one", "give"];

// Only a request to stop or hold on, with nothing else to act on.
fn holding_only(text: &str) -> bool {
    let all: Vec<_> = words(text).collect();
    let fits = |word: &String| STOP.contains(&word.as_str()) || HOLDING.contains(&word.as_str());
    !all.is_empty()
        && all.iter().all(fits)
        && !all.iter().all(|word| FILLERS.contains(&word.as_str()))
}

// Listening noises. A nod while the bot talks isn't a turn, unless the bot just asked something.
const NODS: &[&str] = &[
    "yeah", "yes", "yep", "yup", "ok", "okay", "mm", "mhm", "mm-hm", "mm-hmm", "uh-huh", "hmm",
    "right", "sure", "cool", "nice", "great", "alright", "got", "it",
];
// A turn ending on one of these is still going.
const UNFINISHED: &[&str] = &[
    "and", "or", "but", "so", "because", "then", "um", "uh", "er", "erm", "hmm", "like", "the",
    "a", "an", "to", "of", "with", "for", "if", "that", "which", "my", "your", "our", "is", "are",
    "was", "were", "be", "actually", "also", "plus", "maybe", "i", "we", "you", "it", "in", "on",
    "at", "from", "about", "than", "when", "where", "while", "what", "how", "why", "who", "can",
    "could", "would", "should", "will", "do", "does", "did", "not", "don't", "please", "into",
];

pub(crate) fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
        .map(|word| word.trim_matches('-').to_lowercase())
        .filter(|word| !word.is_empty())
}

// Whether a heard word is one the bot said, or close enough to be the recognizer mishearing its
// echo ("fails" for "files").
fn echoes(word: &str, said: &[String]) -> bool {
    let close = |said: &String| {
        let (a, b): (Vec<_>, Vec<_>) = (word.chars().collect(), said.chars().collect());
        let mut row: Vec<_> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let mut last = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let next = (last + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
                (last, row[j + 1]) = (row[j + 1], next);
            }
        }
        row[b.len()] <= if a.len().min(b.len()) >= 5 { 2 } else { 1 } && a.len() > 2
    };
    said.iter().any(|said| said == word || close(said))
}

// How long to wait after this much was heard before sending it. Words, not the recognizer's
// punctuation, decide, since that punctuation is often missing or wrong.
pub fn pause_for(heard: &str) -> Duration {
    let all: Vec<_> = words(heard).collect();
    let Some(last) = all.last() else { return LONG };
    let tail = heard.trim_end();
    let digits = |word: &String| word.chars().all(|c| c.is_ascii_digit());
    let reading_a_number = all.len() > 1 && digits(last) && digits(&all[all.len() - 2]);
    if tail.ends_with([',', ':', ';', '-']) || tail.ends_with("...") || reading_a_number {
        return LONG;
    }
    if UNFINISHED.contains(&last.as_str()) {
        LONG
    } else if all.len() <= 3 {
        SHORT
    } else {
        DONE
    }
}

// Asking for the work to stop, not just the talking. Only a short request counts, so "never mind
// the March ones" stays a correction and "stop" alone only quiets the bot.
pub fn cancels_work(heard: &str) -> bool {
    const ASKS: &[&str] = &[
        "cancel the job",
        "cancel that",
        "cancel it",
        "cancel everything",
        "cancel the task",
        "stop the job",
        "stop working",
        "stop everything",
        "stop the task",
        "stop what you're doing",
        "abort",
        "never mind",
    ];
    let all: Vec<_> = words(heard).collect();
    let mut request = all.as_slice();
    while request.first().is_some_and(|w| {
        matches!(w.as_str(), "please" | "ok" | "okay" | "hey" | "numo" | "actually")
    }) {
        request = &request[1..];
    }
    if let [verb, you, rest @ ..] = request
        && matches!(verb.as_str(), "can" | "could")
        && you == "you"
    {
        request = if rest.first().is_some_and(|s| s == "please") { &rest[1..] } else { rest };
    }
    while request.last().is_some_and(|w| matches!(w.as_str(), "please" | "now" | "thanks")) {
        request = &request[..request.len() - 1];
    }
    ASKS.contains(&request.join(" ").as_str())
}

// What the user heard of an answer they cut off: the sentences that finished, and about as much
// of the one playing as had played.
pub fn heard_of(told: &str, now: &str, played: f32) -> String {
    let now: Vec<_> = now.split_whitespace().collect();
    let part = (played.clamp(0., 1.) * now.len() as f32) as usize;
    let mut heard = told.trim().to_owned();
    if part > 0 {
        heard = format!("{heard} {}…", now[..part].join(" ")).trim_start().to_owned();
    }
    heard
}

#[derive(Debug, PartialEq, Eq)]
pub enum CutIn {
    // Only the bot's own words, coming back through the mic.
    Echo,
    // "Mm-hm" or "yeah": the user is listening.
    Nod,
    // One word that might be the start of something. Worth a pause, not a stop.
    Unsure,
    Stop,
    Turn,
}

// What words heard while the bot speaks mean. After a question, "yeah" is an answer, not a nod. `said` is everything said in this go, `now` the
// sentence being said. Matching text is a guess: a user quoting the bot word for word reads as
// echo, which only real echo cancellation can tell apart.
pub fn cut_in(heard: &str, said: &str, now: &str) -> CutIn {
    let said: Vec<_> = words(said).collect();
    let asked = now.trim_end().ends_with('?');
    let heard: Vec<_> = words(heard).collect();
    // A stop word is the user's only if it was heard more often than the bot said it, so the
    // bot's own "no" coming back through the mic is never taken as the user stopping it.
    let more = |word: &String| count(&heard, word) > count(&said, word);
    if heard.iter().any(|word| STOP.contains(&word.as_str()) && more(word)) {
        return CutIn::Stop;
    }
    let new: Vec<_> = heard.iter().filter(|word| !echoes(word, &said)).collect();
    let meant: Vec<_> = new.iter().filter(|word| !NODS.contains(&word.as_str())).collect();
    match (new.len(), meant.len()) {
        (0, _) => CutIn::Echo,
        (_, 0) if asked => CutIn::Turn,
        (_, 0) => CutIn::Nod,
        (_, 1) => CutIn::Unsure,
        _ => CutIn::Turn,
    }
}

fn count(all: &[String], word: &str) -> usize {
    all.iter().filter(|other| *other == word).count()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    // The user is talking with nothing playing: send what they said after this long a pause.
    Wait(Duration),
    // Pause the voice while it's unclear whether the user is cutting in.
    Hold,
    // Carry on speaking from where the voice was paused.
    Resume,
    // The user cut in: stop speaking, throw away what's queued, and listen.
    Cut,
}

// What the bot is saying while the user's words arrive.
pub struct Speech<'a> {
    pub said: &'a str,
    pub now: &'a str,
}

// One listening session at a time. Each session's words are taken at most once, and a timer
// set in one session never ends another.
#[derive(Default)]
pub struct Ear {
    session: u64,
    taken: bool,
    held: bool,
    // What the bot had said when the user cut in, so its echo at the front can be dropped.
    echo: Option<String>,
}

impl Ear {
    pub fn started(&mut self) -> u64 {
        *self = Ear { session: self.session + 1, ..Ear::default() };
        self.session
    }

    pub fn session(&self) -> u64 {
        self.session
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn partial(&mut self, heard: &str, speaking: Option<Speech>) -> Act {
        let Some(speech) = speaking else { return Act::Wait(pause_for(heard)) };
        match cut_in(heard, speech.said, speech.now) {
            CutIn::Echo | CutIn::Nod if std::mem::take(&mut self.held) => Act::Resume,
            CutIn::Echo | CutIn::Nod => Act::Nothing,
            CutIn::Unsure if self.held => Act::Nothing,
            CutIn::Unsure => {
                (self.held, self.echo) = (true, Some(speech.said.to_owned()));
                Act::Hold
            }
            CutIn::Stop | CutIn::Turn => {
                self.echo.get_or_insert_with(|| speech.said.to_owned());
                self.held = false;
                Act::Cut
            }
        }
    }

    // The hold ran out with no more words, so the voice carries on. True if it was still held.
    pub fn unhold(&mut self, session: u64) -> bool {
        session == self.session && std::mem::take(&mut self.held)
    }

    // The bot stopped talking with these words heard over it. True if they're the user's, so the
    // session should go on rather than start afresh.
    pub fn speech_ended(&mut self, heard: &str, said: &str) -> bool {
        let act = self.partial(heard, Some(Speech { said, now: "" }));
        self.held = false;
        matches!(act, Act::Hold | Act::Cut)
    }

    // The session's final words, once: without the bot's echo at the front, and nothing at all
    // if the user only said "stop".
    pub fn take(&mut self, heard: &str) -> Option<String> {
        self.take_answer(heard, false)
    }

    pub fn take_answer(&mut self, heard: &str, answering: bool) -> Option<String> {
        if std::mem::replace(&mut self.taken, true) {
            return None;
        }
        let text = self.own(heard);
        let negative = answering
            && matches!(
                words(text).collect::<Vec<_>>().join(" ").as_str(),
                "no" | "nope" | "no please"
            );
        (words(text).next().is_some() && (negative || !holding_only(text))).then(|| text.to_owned())
    }

    // The user cut in with only "wait", "stop" or the like: a person would stop and hand the
    // floor back, not go quiet.
    pub fn yields(&self, heard: &str) -> bool {
        holding_only(self.own(heard))
    }

    fn own<'a>(&self, heard: &'a str) -> &'a str {
        match &self.echo {
            Some(said) => without_echo(heard, said),
            None => heard.trim(),
        }
    }
}

// Drops the bot's words from the front of what was heard, up to the user's first own word.
fn without_echo<'a>(heard: &'a str, said: &str) -> &'a str {
    let said: Vec<_> = words(said).collect();
    // Each stop word the bot said can be dropped as echo as many times as it said it, no more.
    let mut stops: Vec<_> = said.iter().filter(|word| STOP.contains(&word.as_str())).collect();
    let mut rest = heard.trim_start();
    while let Some(token) = rest.split_whitespace().next() {
        let mut own = words(token);
        let echo = own.all(|word| {
            if !STOP.contains(&word.as_str()) {
                return echoes(&word, &said);
            }
            let at = stops.iter().position(|stop| **stop == word);
            at.map(|at| stops.remove(at)).is_some()
        });
        if !echo {
            break;
        }
        rest = rest[token.len()..].trim_start();
    }
    rest.trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAID: &str = "I found three invoices for March. Should I put them in a spreadsheet?";

    #[test]
    fn a_short_stop_is_never_mistaken_for_echo() {
        for word in ["stop", "Wait.", "no", "actually", "hold on", "hang on"] {
            assert_eq!(cut_in(word, SAID, "I found three invoices for March."), CutIn::Stop);
        }
        // Unless it's the bot's own "no" coming back, but a second one is the user's.
        let said = "No, it's not there.";
        assert_eq!(cut_in("no", said, said), CutIn::Echo);
        assert_eq!(cut_in("no it's not there no", said, ""), CutIn::Stop);
    }

    #[test]
    fn the_bots_own_voice_is_only_echo() {
        let saying = "I renamed twelve files in Receipts. Want me to sort them by month?";
        assert_eq!(cut_in("I renamed twelve fails", saying, ""), CutIn::Echo);
        assert_eq!(cut_in("Hold on, use the year", saying, ""), CutIn::Stop);
        assert_eq!(cut_in("use the year instead", saying, ""), CutIn::Turn);
        assert_eq!(
            cut_in("found three invoices", SAID, "I found three invoices for March."),
            CutIn::Echo
        );
        assert_eq!(cut_in("", SAID, ""), CutIn::Echo);
    }

    #[test]
    fn a_nod_is_a_nod_unless_the_bot_asked() {
        assert_eq!(cut_in("mm-hm", SAID, "I found three invoices for March."), CutIn::Nod);
        assert_eq!(cut_in("yeah", SAID, "Should I put them in a spreadsheet?"), CutIn::Turn);
    }

    #[test]
    fn one_new_word_pauses_and_two_take_the_turn() {
        assert_eq!(cut_in("found louder", SAID, ""), CutIn::Unsure);
        assert_eq!(cut_in("only the auth module", SAID, ""), CutIn::Turn);
        // Quoting the bot word for word can't be told from echo by text alone.
        assert_eq!(cut_in("three invoices for March", SAID, ""), CutIn::Echo);
    }

    #[test]
    fn unfinished_turns_get_longer_to_go_on() {
        assert_eq!(pause_for("check the invoices"), SHORT);
        assert_eq!(pause_for("check the invoices for March please now"), DONE);
        for heard in [
            "check the invoices and",
            "um",
            "match them to the, um",
            "first acme,",
            "can you",
            "my number is 98 45",
            "I don't",
            "wait...",
        ] {
            assert_eq!(pause_for(heard), LONG, "{heard}");
        }
    }

    #[test]
    fn a_cut_in_keeps_the_users_first_words_and_drops_the_echo() {
        let mut ear = Ear::default();
        ear.started();
        let speech = || Some(Speech { said: SAID, now: "I found three invoices for March." });
        assert_eq!(ear.partial("three invoices", speech()), Act::Nothing);
        assert_eq!(ear.partial("three invoices wait only acme", speech()), Act::Cut);
        assert_eq!(ear.partial("three invoices wait, only acme's", None), Act::Wait(DONE));
        assert_eq!(
            ear.take("three invoices wait, only acme's").as_deref(),
            Some("wait, only acme's")
        );
    }

    #[test]
    fn a_bare_stop_quiets_the_bot_and_sends_nothing() {
        let mut ear = Ear::default();
        ear.started();
        assert_eq!(ear.partial("stop", Some(Speech { said: SAID, now: "" })), Act::Cut);
        assert_eq!(ear.take("Stop."), None);
    }

    #[test]
    fn an_unclear_word_pauses_then_carries_on() {
        let mut ear = Ear::default();
        let session = ear.started();
        let speech = || Some(Speech { said: SAID, now: "" });
        assert_eq!(ear.partial("cough", speech()), Act::Hold);
        assert_eq!(ear.partial("cough", speech()), Act::Nothing);
        assert!(ear.unhold(session));
        assert!(!ear.unhold(session));
        // The recognizer taking the word back carries on at once.
        ear.started();
        assert_eq!(ear.partial("cough", speech()), Act::Hold);
        assert_eq!(ear.partial("", speech()), Act::Resume);
    }

    #[test]
    fn words_said_as_the_bot_finishes_are_kept() {
        let mut ear = Ear::default();
        ear.started();
        assert!(!ear.speech_ended("a spreadsheet", SAID));
        assert!(ear.speech_ended("a spreadsheet yes please", SAID));
        assert_eq!(ear.take("a spreadsheet yes please").as_deref(), Some("yes please"));
    }

    #[test]
    fn a_bare_stop_hands_the_floor_back_and_words_do_not() {
        let saying = "I found three receipts from March";
        let speech = || Some(Speech { said: saying, now: saying });
        let mut ear = Ear::default();
        assert_eq!(ear.partial("wait", speech()), Act::Cut);
        assert!(ear.yields("wait"));
        assert!(ear.yields("hold on, sorry"));
        assert!(ear.yields("I found three wait"));
        assert!(!ear.yields("wait, use the April ones"));
        assert!(!ear.yields("I found three"));
        assert!(ear.yields("one sec") && ear.yields("give me a moment"));
        assert!(!ear.yields("") && !ear.yields("um") && !ear.yields("give me the total"));
        assert_eq!(ear.take("hold on"), None);
    }

    #[test]
    fn the_bots_own_stop_word_is_never_sent_back_to_it() {
        let said = "No, it's not there.";
        let mut ear = Ear::default();
        ear.started();
        assert!(!ear.speech_ended("no it's not there", said));
        ear.started();
        assert_eq!(ear.partial("no it's not there wait", Some(Speech { said, now: "" })), Act::Cut);
        assert_eq!(ear.take("No, it's not there. Wait, stop."), None);
        ear.started();
        ear.partial("no it's not there wait", Some(Speech { said, now: "" }));
        assert_eq!(
            ear.take("No, it's not there. Wait, use March").as_deref(),
            Some("Wait, use March")
        );
    }

    #[test]
    fn no_answers_a_question_and_still_stops_a_monologue() {
        let mut ear = Ear::default();
        assert_eq!(ear.take_answer("No.", true).as_deref(), Some("No."));
        assert_eq!(ear.take_answer("No.", true), None);
        ear.started();
        assert_eq!(ear.take_answer("No.", false), None);
    }

    #[test]
    fn only_a_short_clear_ask_cancels_the_work() {
        for heard in
            ["Cancel the job.", "stop working", "OK, never mind", "abort", "cancel that please"]
        {
            assert!(cancels_work(heard), "{heard}");
        }
        for heard in [
            "stop",
            "stop talking",
            "never mind the March ones, do April",
            "cancel items",
            "don't cancel the job",
            "never mind the March ones",
            "do not stop working",
            "why did you stop working?",
        ] {
            assert!(!cancels_work(heard), "{heard}");
        }
    }

    #[test]
    fn what_was_heard_of_a_cut_off_answer() {
        let now = "Should I put them in a spreadsheet?";
        assert_eq!(heard_of("I found three.", now, 0.5), "I found three. Should I put…");
        assert_eq!(heard_of("", now, 0.), "");
        assert_eq!(heard_of("", now, 2.), "Should I put them in a spreadsheet?…");
    }

    #[test]
    fn hesitations_names_and_code_survive() {
        let mut ear = Ear::default();
        ear.started();
        let heard = "Um, don't touch src/auth.rs, ask Priya first — I mean €40.";
        assert_eq!(ear.take(heard).as_deref(), Some(heard));
    }

    // Many turns with events in a shuffled order: each session's words are taken at most once,
    // and nothing panics. floor.rs has the same for when a turn ends.
    #[test]
    fn shuffled_events_never_take_a_session_twice() {
        let mut seed = 7u64;
        let mut roll = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let lines = ["stop", "check the auth module", "mm-hm", "", "found three", "and um"];
        let mut ear = Ear::default();
        let mut sent = std::collections::HashMap::new();
        for _ in 0..2000 {
            let heard = lines[roll(lines.len() as u64) as usize];
            let speaking = roll(2) == 0;
            match roll(5) {
                0 => _ = ear.started(),
                1 | 2 => {
                    let speech = speaking.then_some(Speech { said: SAID, now: "" });
                    _ = ear.partial(heard, speech);
                }
                3 => {
                    if ear.take(heard).is_some() {
                        *sent.entry(ear.session()).or_insert(0) += 1;
                    }
                }
                _ => _ = ear.unhold(ear.session()),
            }
        }
        assert!(sent.len() > 50, "too few turns were exercised");
        assert!(sent.values().all(|&times| times == 1));
    }
}
