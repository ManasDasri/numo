use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::Value;

use crate::{
    changes::{self, Batch, Change},
    claude_code::{Event, Places, Session, Setup},
    door::Door,
    folder::Folder,
    mcp::{Outcome, Tools},
    prompts,
    read::{self, Content},
    record::{Card, Helper, HelperState, JobInfo, Line, Plan, Record, Step},
};

const MAX_CALLS: usize = 200;
const MAX_WORK: Duration = Duration::from_secs(30 * 60);
const MAX_HELPERS: usize = 12;
const HELPERS_AT_ONCE: usize = 3;
const LEAD_DOLLARS: u32 = 5;
const HELPER_DOLLARS: u32 = 1;
// Helpers mostly read, so they use a lighter model and spend less of the user's plan.
const HELPER_MODEL: &str = "sonnet";

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Added(Line),
    Changed(usize, Line),
    Job(JobInfo),
    Working(bool),
    Problem(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
    Text(String),
}

impl Answer {
    pub fn typed(text: &str) -> Self {
        match text.trim().trim_end_matches(['.', '!']).to_lowercase().as_str() {
            "yes" | "y" | "ok" | "okay" | "go ahead" | "do it" => Self::Yes,
            "no" | "n" | "don't" | "no thanks" => Self::No,
            _ => Self::Text(text.into()),
        }
    }
}

pub struct Job(Arc<Inner>);

// A card that's still waiting would otherwise keep the job, and Claude Code, running.
impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Inner {
    places: Places,
    folder: Folder,
    record: Arc<Record>,
    state: Mutex<State>,
    // One card at a time, so a typed answer can't land on the wrong one.
    card: Mutex<()>,
    notify: Box<dyn Fn(Update) + Send + Sync>,
}

struct State {
    info: JobInfo,
    lines: Vec<Line>,
    session: Option<(Session, Door)>,
    // Goes up whenever a session starts or stops, so old ones can be told apart.
    run: usize,
    working: bool,
    // Streamed text is saved when it pauses, not on every word.
    unsaved: bool,
    waiting: HashMap<usize, (Sender<Answer>, Instant)>,
    // What the user undid since the last message, so the bot isn't left believing it.
    undone: Vec<String>,
    calls: usize,
    helpers: usize,
    started: Instant,
    waited: Duration,
}

#[derive(Deserialize)]
struct Task {
    name: String,
    brief: String,
}

#[derive(Deserialize)]
struct Quote {
    path: String,
    quote: String,
}

impl Job {
    pub fn open(
        record: Arc<Record>,
        id: i64,
        places: Places,
        notify: impl Fn(Update) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let info = record.job(id).map_err(io::Error::other)?;
        let folder = Folder::open(&info.folder)?;
        let mut lines = record.lines(id).map_err(io::Error::other)?;
        for (index, line) in lines.iter_mut().enumerate() {
            if close_open_line(line) {
                record.save_line(id, index, line).map_err(io::Error::other)?;
            }
        }
        let state = State {
            info,
            lines,
            session: None,
            run: 0,
            working: false,
            unsaved: false,
            waiting: HashMap::new(),
            undone: Vec::new(),
            calls: 0,
            helpers: 0,
            started: Instant::now(),
            waited: Duration::ZERO,
        };
        let notify = Box::new(notify);
        Ok(Self(Arc::new(Inner {
            places,
            folder,
            record,
            state: Mutex::new(state),
            card: Mutex::new(()),
            notify,
        })))
    }

    pub fn lines(&self) -> Vec<Line> {
        self.0.state().lines.clone()
    }

    pub fn info(&self) -> JobInfo {
        self.0.state().info.clone()
    }

    pub fn send(&self, text: &str) -> io::Result<()> {
        let job = &self.0;
        let mut state = job.state();
        // Typing while a card is open answers the card.
        if let Some(index) = state.waiting.keys().next().copied() {
            drop(state);
            self.answer(index, Answer::typed(text));
            return Ok(());
        }
        let fresh = state.session.is_none();
        let resumed = state.info.session.is_some();
        if fresh {
            job.connect(&mut state)?;
        }
        if !state.working {
            (state.calls, state.helpers) = (0, 0);
            (state.started, state.waited) = (Instant::now(), Duration::ZERO);
        }
        if state.info.title.is_empty() {
            state.info.title = text.lines().next().unwrap_or_default().chars().take(60).collect();
            job.save_info(&state);
        }
        let mut reminder = if fresh && !resumed { recap(&state) } else { String::new() };
        for summary in std::mem::take(&mut state.undone) {
            reminder += &format!("(The user undid this: {summary})\n\n");
        }
        job.add(&mut state, Line::Ask(text.into()));
        let sent = match &mut state.session {
            Some((session, _)) => session.send(&format!("{reminder}{text}")),
            None => Ok(()),
        };
        if sent.is_err() {
            job.disconnect(&mut state);
            return Err(io::Error::other("Claude Code stopped. Send that again to restart it."));
        }
        job.set_working(&mut state, true);
        Ok(())
    }

    pub fn answer(&self, index: usize, answer: Answer) {
        let mut state = self.0.state();
        if let Some((waiting, asked)) = state.waiting.remove(&index) {
            state.waited += asked.elapsed();
            _ = waiting.send(answer);
        }
    }

    pub fn stop(&self) {
        let mut state = self.0.state();
        if state.working {
            self.0.disconnect(&mut state);
            self.0.add(&mut state, Line::Note("Stopped".into()));
        }
    }

    pub fn set_ask_first(&self, ask_first: bool) {
        let mut state = self.0.state();
        state.info.ask_first = ask_first;
        self.0.save_info(&state);
    }

    pub fn undo(&self, index: usize) -> io::Result<()> {
        let mut state = self.0.state();
        let Some(Line::Changed(batch)) = state.lines.get(index) else { return Ok(()) };
        let mut batch = batch.clone();
        changes::undo(&mut batch, &self.0.backups(&state, index))?;
        state.undone.push(batch.summary.clone());
        self.0.change(&mut state, index, Line::Changed(batch));
        Ok(())
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // Every bot needs its own: a shared name would let one job reach another's folder.
    fn new_door(&self, tools: Tools) -> io::Result<Door> {
        static OPENED: AtomicUsize = AtomicUsize::new(0);
        let number = OPENED.fetch_add(1, Ordering::Relaxed);
        let name = format!("run/{}-{number}.sock", std::process::id());
        Door::open(self.places.home.join(name), tools)
    }

    fn backups(&self, state: &State, index: usize) -> PathBuf {
        self.places.home.join("backups").join(state.info.id.to_string()).join(index.to_string())
    }

    fn add(&self, state: &mut State, line: Line) -> usize {
        self.save_stream(state);
        let index = state.lines.len();
        state.lines.push(line.clone());
        self.save_line(state, index);
        (self.notify)(Update::Added(line));
        index
    }

    fn change(&self, state: &mut State, index: usize, line: Line) {
        state.lines[index] = line.clone();
        self.save_line(state, index);
        (self.notify)(Update::Changed(index, line));
    }

    fn stream(&self, state: &mut State, text: &str) {
        let last = state.lines.len().wrapping_sub(1);
        let Some(Line::Reply(reply)) = state.lines.get_mut(last) else {
            self.add(state, Line::Reply(text.into()));
            return;
        };
        reply.push_str(text);
        state.unsaved = true;
        (self.notify)(Update::Changed(last, state.lines[last].clone()));
    }

    fn save_stream(&self, state: &mut State) {
        if std::mem::take(&mut state.unsaved) {
            self.save_line(state, state.lines.len() - 1);
        }
    }

    fn save_line(&self, state: &State, index: usize) {
        if let Err(error) = self.record.save_line(state.info.id, index, &state.lines[index]) {
            (self.notify)(Update::Problem(format!("Couldn't save this job: {error}")));
        }
    }

    fn save_info(&self, state: &State) {
        if let Err(error) = self.record.save(&state.info) {
            (self.notify)(Update::Problem(format!("Couldn't save this job: {error}")));
        }
        (self.notify)(Update::Job(state.info.clone()));
    }

    fn set_working(&self, state: &mut State, working: bool) {
        self.save_stream(state);
        if state.working != working {
            state.working = working;
            (self.notify)(Update::Working(working));
        }
    }

    fn connect(self: &Arc<Self>, state: &mut State) -> io::Result<()> {
        state.run += 1;
        let run = state.run;
        let job = Arc::downgrade(self);
        let call = move |name: &str, input: &Value| match job.upgrade() {
            Some(job) => job.call(run, name, input),
            None => Err("This job was closed.".into()),
        };
        let door = self.new_door(Tools { list: prompts::lead_tools(), call: Box::new(call) })?;
        let job = Arc::downgrade(self);
        let session = Session::start(
            &self.places,
            &Setup {
                door: door.path(),
                prompt: prompts::LEAD,
                model: None,
                resume: state.info.session.as_deref(),
                keep: true,
                dollars: LEAD_DOLLARS,
            },
            move |event| on_event(&job, run, event),
        )?;
        state.session = Some((session, door));
        Ok(())
    }

    // Claude Code forgets old conversations, so carry on from Numo's own record.
    fn start_over(self: &Arc<Self>, state: &mut State) -> io::Result<()> {
        state.info.session = None;
        self.save_info(state);
        self.connect(state)?;
        let text = format!("{}Carry on with the last thing I asked.", recap(state));
        state.session.as_mut().map_or(Ok(()), |(session, _)| session.send(&text))
    }

    fn disconnect(&self, state: &mut State) {
        state.run += 1;
        state.session = None;
        // Dropping the senders wakes every tool call that was waiting on a card.
        state.waiting.clear();
        for index in 0..state.lines.len() {
            let mut line = state.lines[index].clone();
            if close_open_line(&mut line) {
                self.change(state, index, line);
            }
        }
        self.set_working(state, false);
    }

    fn fail(&self, state: &mut State, reason: &str) {
        self.disconnect(state);
        (self.notify)(Update::Problem(reason.into()));
    }

    // Returns an error once the run is over or has used up its limits.
    fn check_limits(&self, state: &mut State, run: usize) -> Result<(), String> {
        if state.run != run {
            return Err("The user stopped this job.".into());
        }
        let over = if state.calls > MAX_CALLS {
            format!(
                "Numo stopped after {MAX_CALLS} steps without finishing. Say \"carry on\" to continue."
            )
        } else if state.waiting.is_empty() && state.started.elapsed() > MAX_WORK + state.waited {
            "Numo stopped after 30 minutes of work. Say \"carry on\" to continue.".into()
        } else {
            return Ok(());
        };
        self.fail(state, &over);
        Err(over)
    }

    fn call(self: &Arc<Self>, run: usize, name: &str, input: &Value) -> Outcome {
        let mut state = self.state();
        state.calls += 1;
        self.check_limits(&mut state, run)?;
        self.set_working(&mut state, true);
        drop(state);
        match name {
            "list_files" | "read_file" => self.look(run, name, input, true),
            "set_plan" => self.set_plan(input),
            "remember" => self.remember(input),
            "delegate" => self.delegate(run, get(input, "tasks")?),
            "change_files" => {
                self.change_files(run, get(input, "summary")?, get(input, "changes")?)
            }
            "ask_user" => {
                let choices = get(input, "choices").unwrap_or_default();
                let card = Card::Question { text: get(input, "question")?, choices };
                match self.ask(run, card)? {
                    Answer::Text(text) => Ok(Content::Text(text)),
                    Answer::Yes => Ok(Content::Text("Yes".into())),
                    Answer::No => Ok(Content::Text("The user chose not to answer.".into())),
                }
            }
            _ => Err("There is no such tool.".into()),
        }
    }

    fn look(&self, run: usize, name: &str, input: &Value, show: bool) -> Outcome {
        let path: String = get(input, "path").unwrap_or_default();
        let found = match name {
            "list_files" => self.folder.list(&path).map(Content::Text),
            _ => self
                .folder
                .existing(&path)
                .and_then(|full| read::read(&full, input["part"].as_u64().unwrap_or(1) as usize)),
        };
        if show && found.is_ok() {
            let mut state = self.state();
            if state.run == run {
                self.show_look(&mut state, if name == "list_files" { None } else { Some(&path) });
            }
        }
        found.map_err(|error| error.to_string())
    }

    // Reading ten files in a row is one line in the chat, not ten.
    fn show_look(&self, state: &mut State, path: Option<&str>) {
        let Some(path) = path else {
            if !matches!(state.lines.last(), Some(Line::Note(_))) {
                self.add(state, Line::Note("Looked through the folder".into()));
            }
            return;
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        match state.lines.last() {
            Some(Line::Note(note)) if note.starts_with("Read ") => {
                let count = note.strip_suffix(" files").and_then(|note| note[5..].parse().ok());
                let count = count.unwrap_or(1) + 1;
                let last = state.lines.len() - 1;
                self.change(state, last, Line::Note(format!("Read {count} files")));
            }
            _ => _ = self.add(state, Line::Note(format!("Read {name}"))),
        }
    }

    fn set_plan(&self, input: &Value) -> Outcome {
        let mut state = self.state();
        let (goal, steps): (String, Vec<Step>) = (get(input, "goal")?, get(input, "steps")?);
        state.info.title = goal.clone();
        state.info.plan = Plan { goal, steps, facts: std::mem::take(&mut state.info.plan.facts) };
        self.save_info(&state);
        Ok(Content::Text("The user can see the plan.".into()))
    }

    fn remember(&self, input: &Value) -> Outcome {
        let mut state = self.state();
        state.info.plan.facts.push(get(input, "fact")?);
        self.save_info(&state);
        Ok(Content::Text("Kept.".into()))
    }

    fn change_files(&self, run: usize, summary: String, changes: Vec<Change>) -> Outcome {
        changes::check(&self.folder, &changes).map_err(|error| error.to_string())?;
        if self.state().info.ask_first {
            let card = Card::Changes { summary: summary.clone(), changes: changes.clone() };
            match self.ask(run, card)? {
                Answer::Yes => {}
                Answer::No => return Err("The user said no. Nothing was changed.".into()),
                Answer::Text(text) => {
                    return Err(format!(
                        "Nothing was changed. The user wants something else: {text}"
                    ));
                }
            }
        }
        let mut state = self.state();
        if state.run != run {
            return Err("The user stopped this job.".into());
        }
        let backups = self.backups(&state, state.lines.len());
        let batch = changes::apply(&self.folder, &backups, &summary, changes)
            .map_err(|error| format!("Nothing was changed: {error}."))?;
        self.add(&mut state, Line::Changed(batch));
        Ok(Content::Text("Done. The user can undo this.".into()))
    }

    fn ask(&self, run: usize, card: Card) -> Result<Answer, String> {
        let _turn = self.card.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (sender, receiver) = mpsc::channel();
        let mut state = self.state();
        if state.run != run {
            return Err("The user stopped this job.".into());
        }
        let index = self.add(&mut state, Line::Card { card: card.clone(), answer: None });
        state.waiting.insert(index, (sender, Instant::now()));
        drop(state);
        let answer = receiver.recv().map_err(|_| "The user stopped this job.".to_owned())?;
        let shown = match &answer {
            Answer::Yes => "Yes".into(),
            Answer::No => "No".into(),
            Answer::Text(text) => text.clone(),
        };
        let mut state = self.state();
        self.change(&mut state, index, Line::Card { card, answer: Some(shown) });
        Ok(answer)
    }

    fn delegate(self: &Arc<Self>, run: usize, tasks: Vec<Task>) -> Outcome {
        let mut state = self.state();
        if tasks.is_empty() || state.helpers + tasks.len() > MAX_HELPERS {
            let left = MAX_HELPERS - state.helpers;
            return Err(format!(
                "You can use {left} more helpers for this request. Combine tasks."
            ));
        }
        state.helpers += tasks.len();
        let waiting = |task: &Task| Helper { name: task.name.clone(), state: HelperState::Waiting };
        let index = self.add(&mut state, Line::Helpers(tasks.iter().map(waiting).collect()));
        drop(state);

        let next = Mutex::new(0..tasks.len());
        let reports = Mutex::new(vec![String::new(); tasks.len()]);
        thread::scope(|scope| {
            for _ in 0..HELPERS_AT_ONCE.min(tasks.len()) {
                scope.spawn(|| {
                    loop {
                        let Some(number) = next.lock().unwrap().next() else { break };
                        self.show_helper(run, index, number, HelperState::Working);
                        let (shown, report) = match self.help(run, &tasks[number].brief) {
                            Ok((report, quotes)) => (HelperState::Done { quotes }, report),
                            Err(error) => {
                                (HelperState::Failed(error.clone()), format!("Failed: {error}"))
                            }
                        };
                        self.show_helper(run, index, number, shown);
                        reports.lock().unwrap()[number] =
                            format!("## {}\n{report}", tasks[number].name);
                    }
                });
            }
        });
        self.check_limits(&mut self.state(), run)?;
        Ok(Content::Text(reports.into_inner().unwrap().join("\n\n")))
    }

    fn show_helper(&self, run: usize, index: usize, number: usize, shown: HelperState) {
        let mut state = self.state();
        if state.run != run {
            return;
        }
        if let Line::Helpers(mut helpers) = state.lines[index].clone() {
            helpers[number].state = shown;
            self.change(&mut state, index, Line::Helpers(helpers));
        }
    }

    fn help(self: &Arc<Self>, run: usize, brief: &str) -> Result<(String, usize), String> {
        let (sender, done) = mpsc::channel();
        let (job, report) = (Arc::downgrade(self), sender.clone());
        let call = move |name: &str, input: &Value| {
            let job = job.upgrade().ok_or("This job was closed.")?;
            let mut state = job.state();
            state.calls += 1;
            job.check_limits(&mut state, run)?;
            drop(state);
            match name {
                "list_files" | "read_file" => job.look(run, name, input, false),
                "report" => {
                    let evidence: Vec<Quote> = get(input, "evidence")?;
                    let quotes = job.check_quotes(&evidence)?;
                    _ = report.send(Ok((
                        write_report(&get::<String>(input, "findings")?, &evidence),
                        quotes,
                    )));
                    Ok(Content::Text("Thank you, that's everything.".into()))
                }
                _ => Err("There is no such tool.".into()),
            }
        };
        let tools = Tools { list: prompts::helper_tools(), call: Box::new(call) };
        let door = self.new_door(tools).map_err(|e| e.to_string())?;
        let setup = Setup {
            door: door.path(),
            prompt: prompts::HELPER,
            model: Some(HELPER_MODEL),
            resume: None,
            keep: false,
            dollars: HELPER_DOLLARS,
        };
        let mut session = Session::start(&self.places, &setup, move |event| match event {
            Event::TurnDone => _ = sender.send(Err("It finished without reporting back.".into())),
            Event::TurnFailed(reason) | Event::Closed(reason) => _ = sender.send(Err(reason)),
            _ => {}
        })
        .map_err(|error| error.to_string())?;
        session.send(brief).map_err(|error| error.to_string())?;
        loop {
            match done.recv_timeout(Duration::from_millis(500)) {
                Ok(outcome) => return outcome,
                Err(RecvTimeoutError::Timeout) => self.check_limits(&mut self.state(), run)?,
                Err(RecvTimeoutError::Disconnected) => return Err("It stopped.".into()),
            }
        }
    }

    // Returns how many quotes were found word for word in their files.
    fn check_quotes(&self, evidence: &[Quote]) -> Result<usize, String> {
        let mut found = 0;
        for Quote { path, quote } in evidence {
            let full = self.folder.existing(path).map_err(|error| format!("{path}: {error}"))?;
            match read::text(&full).map_err(|error| format!("{path}: {error}"))? {
                Some(text) if read::contains(&text, quote) => found += 1,
                Some(_) => {
                    return Err(format!(
                        "\"{quote}\" isn't in {path}. Read it again, correct your findings and report once more."
                    ));
                }
                // Photos and scans have no text to check against.
                None => {}
            }
        }
        Ok(found)
    }
}

fn on_event(job: &Weak<Inner>, run: usize, event: Event) {
    let Some(job) = job.upgrade() else { return };
    let mut state = job.state();
    if state.run != run {
        return;
    }
    match event {
        Event::Session(session) => {
            if state.info.session.as_ref() != Some(&session) {
                state.info.session = Some(session);
                job.save_info(&state);
            }
        }
        Event::Paragraph => {
            job.set_working(&mut state, true);
            if let Some(Line::Reply(_)) = state.lines.last() {
                job.stream(&mut state, "\n\n");
            }
        }
        Event::Text(text) => job.stream(&mut state, &text),
        Event::TurnDone => job.set_working(&mut state, false),
        Event::TurnFailed(reason) | Event::Closed(reason) => {
            let forgotten = reason.contains("No conversation found");
            if !forgotten || job.start_over(&mut state).is_err() {
                job.fail(&mut state, &reason);
            }
        }
    }
}

fn close_open_line(line: &mut Line) -> bool {
    match line {
        Line::Card { answer: answer @ None, .. } => *answer = Some("Not answered".into()),
        Line::Helpers(helpers) => {
            let open = |helper: &&mut Helper| {
                matches!(helper.state, HelperState::Waiting | HelperState::Working)
            };
            let mut closed = false;
            for helper in helpers.iter_mut().filter(open) {
                helper.state = HelperState::Failed("Stopped".into());
                closed = true;
            }
            return closed;
        }
        _ => return false,
    }
    true
}

// What a new conversation needs to pick up an old job.
fn recap(state: &State) -> String {
    if state.lines.is_empty() {
        return String::new();
    }
    let plan = serde_json::to_string(&state.info.plan).unwrap_or_default();
    let said = state.lines.iter().filter_map(|line| match line {
        Line::Ask(text) => Some(format!("User: {text}")),
        Line::Reply(text) => Some(format!("You: {text}")),
        Line::Changed(Batch { summary, undone, .. }) => {
            Some(format!("{}: {summary}", if *undone { "Undone" } else { "Changed" }))
        }
        _ => None,
    });
    let said: Vec<String> = said.collect();
    let recent = said[said.len().saturating_sub(20)..].join("\n");
    format!("<job_so_far>\nPlan and facts: {plan}\n{recent}\n</job_so_far>\n\n")
}

fn write_report(findings: &str, evidence: &[Quote]) -> String {
    let quotes = evidence.iter().filter(|quote| !quote.quote.is_empty());
    let quotes: Vec<String> =
        quotes.map(|Quote { path, quote }| format!("- {path}: \"{quote}\"")).collect();
    format!("{findings}\n\nChecked quotes:\n{}", quotes.join("\n"))
}

fn get<T: for<'a> Deserialize<'a>>(input: &Value, field: &str) -> Result<T, String> {
    T::deserialize(&input[field]).map_err(|error| format!("{field}: {error}"))
}
