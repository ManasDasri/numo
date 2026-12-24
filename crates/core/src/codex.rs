use std::{
    fs, io,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    claude_code::{Account, Event, Limit, Places, Setup, find_program},
    folder::make_private,
    mcp::SERVER,
};

// Codex's own tools stay off, so a bot can only use Numo's.
const OFF: [&str; 14] = [
    "shell_tool",
    "unified_exec",
    "view_image",
    "browser_use",
    "computer_use",
    "apps",
    "plugins",
    "hooks",
    "in_app_browser",
    "sleep_tool",
    "tool_suggest",
    "multi_agent",
    "goals",
    "memories",
];

// How long Codex gets to answer a request before Numo gives up on it.
const DEADLINE: Duration = Duration::from_secs(30);

pub const SIGNED_OUT: &str = "Numo isn't signed in to ChatGPT. Sign in from this bot's settings.";

pub fn find() -> Option<PathBuf> {
    find_program("codex")
}

// Numo's own Codex folder, so the user's Codex settings, tools and memories stay out of it.
pub fn home(numo_home: &Path) -> PathBuf {
    numo_home.join("codex")
}

pub fn account(codex: &Path, home: &Path) -> Account {
    match Server::start(codex, home).and_then(|mut server| server.call("account/read", json!({}))) {
        Ok(read) if read["account"]["type"] == "chatgpt" => Account::SignedIn,
        _ => Account::SignedOut,
    }
}

// The models this ChatGPT plan offers, as ids and names.
pub fn models(codex: &Path, home: &Path) -> io::Result<Vec<(String, String)>> {
    let list = Server::start(codex, home)?.call("model/list", json!({}))?;
    let models = list["data"].as_array().into_iter().flatten();
    let named = models.filter_map(|model| {
        let id = model["id"].as_str().or(model["model"].as_str())?;
        Some((id.to_owned(), model["displayName"].as_str().unwrap_or(id).to_owned()))
    });
    Ok(named.collect())
}

// The plan's limits, read without sending anything.
pub fn usage(codex: &Path, home: &Path) -> io::Result<Vec<Limit>> {
    let read = Server::start(codex, home)?.call("account/rateLimits/read", json!(null))?;
    Ok(limits(&read["rateLimits"]))
}

fn limits(snapshot: &Value) -> Vec<Limit> {
    let windows = [&snapshot["primary"], &snapshot["secondary"]];
    let limits = windows.into_iter().filter(|window| window.is_object()).map(|window| Limit {
        window: match window["windowDurationMins"].as_i64().unwrap_or_default() {
            300 => "5 hours".into(),
            10080 => "Week".into(),
            43200 => "Month".into(),
            minutes if minutes % 1440 == 0 => format!("{} days", minutes / 1440),
            minutes => format!("{} hours", minutes / 60),
        },
        used: window["usedPercent"].as_f64().unwrap_or_default() as f32 / 100.,
        resets: window["resetsAt"].as_i64(),
    });
    limits.collect()
}

// Codex's own ChatGPT sign-in in the browser. Dropping it cancels.
pub struct SignIn {
    _server: Server,
    done: Arc<Mutex<Option<Result<(), String>>>>,
}

impl SignIn {
    pub fn start(codex: &Path, home: &Path) -> io::Result<Self> {
        let mut server = Server::start(codex, home)?;
        let login = server.call("account/login/start", json!({ "type": "chatgpt" }))?;
        let url = login["authUrl"].as_str().ok_or_else(|| io::Error::other("No sign-in page."))?;
        open(url)?;
        let done = Arc::new(Mutex::new(None));
        let finished = done.clone();
        server.listen(move |message, _| {
            if message["method"] == "account/login/completed" {
                let params = &message["params"];
                let error = params["error"].as_str().unwrap_or("Sign-in didn't finish.");
                let result = if params["success"] == true { Ok(()) } else { Err(error.into()) };
                *finished.lock().unwrap() = Some(result);
            } else if message["method"] == "numo/closed" {
                finished.lock().unwrap().get_or_insert(Err("Codex stopped.".into()));
            }
        });
        Ok(Self { _server: server, done })
    }

    pub fn finished(&mut self) -> io::Result<bool> {
        match self.done.lock().unwrap().clone() {
            None => Ok(false),
            Some(result) => result.map(|()| true).map_err(io::Error::other),
        }
    }
}

// One running conversation. Dropping it stops Codex.
pub struct Session {
    server: Server,
    turn: Arc<Mutex<Turn>>,
}

// Codex runs one turn at a time. What the user adds meanwhile steers the turn that's running.
#[derive(Default)]
struct Turn {
    thread: String,
    effort: Option<String>,
    active: Option<String>,
    starting: bool,
    // Said before Codex told us the new turn's id.
    queued: Vec<String>,
    // Steers sent and not yet answered, by request id, in case the turn ended first.
    steering: Vec<(String, String)>,
    next: u64,
}

impl Turn {
    // The message to send `text` with: into the running turn, or as a new one.
    fn send(&mut self, text: &str) -> Option<Value> {
        self.next += 1;
        let input = [json!({ "type": "text", "text": text })];
        if let Some(turn) = &self.active {
            let id = format!("steer-{}", self.next);
            self.steering.push((id.clone(), text.into()));
            let steer = json!({ "threadId": self.thread, "input": input, "expectedTurnId": turn });
            return Some(json!({ "id": id, "method": "turn/steer", "params": steer }));
        }
        if self.starting {
            self.queued.push(text.into());
            return None;
        }
        self.starting = true;
        let start = json!({ "threadId": self.thread, "input": input, "effort": self.effort });
        Some(
            json!({ "id": format!("start-{}", self.next), "method": "turn/start", "params": start }),
        )
    }

    // Keeps track of turns, and says what to send back. Returns false for messages that are
    // only bookkeeping, or about a turn that has already finished.
    fn heard(&mut self, message: &Value, send: &dyn Fn(Value)) -> bool {
        let id = message["id"].as_str().unwrap_or_default();
        if message.get("method").is_none() && id.starts_with("steer-") {
            let Some(at) = self.steering.iter().position(|(steer, _)| steer == id) else {
                return false;
            };
            let (_, text) = self.steering.remove(at);
            // The turn ended before the steer reached it, so the words start the next one.
            if message.get("error").is_some() {
                self.active = None;
                if let Some(start) = self.send(&text) {
                    send(start);
                }
            }
            return false;
        }
        let turn = message["params"]["turn"]["id"].as_str();
        match message["method"].as_str() {
            Some("turn/started") => {
                self.begun(turn, send);
                false
            }
            Some("turn/completed") if turn.is_some() && turn != self.active.as_deref() => false,
            Some("turn/completed") => {
                self.active = None;
                true
            }
            None if id.starts_with("start-") && message.get("error").is_some() => {
                (self.starting, self.queued) = (false, Vec::new());
                true
            }
            None if id.starts_with("start-") => {
                self.begun(message["result"]["turn"]["id"].as_str(), send);
                false
            }
            _ => true,
        }
    }

    // Codex has said the new turn's id, by its answer or its notice, whichever came first.
    fn begun(&mut self, turn: Option<&str>, send: &dyn Fn(Value)) {
        if !self.starting {
            return;
        }
        (self.active, self.starting) = (turn.map(str::to_owned), false);
        for text in std::mem::take(&mut self.queued) {
            if let Some(steer) = self.send(&text) {
                send(steer);
            }
        }
    }
}

impl Session {
    pub fn start(
        places: &Places,
        setup: &Setup,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let codex = places.codex.as_deref().ok_or_else(|| {
            io::Error::other("ChatGPT bots need Codex. Install it, then send that again.")
        })?;
        let home = home(&places.home);
        let mut server = Server::start(codex, &home)?;
        if server.call("account/read", json!({}))?["account"]["type"] != "chatgpt" {
            return Err(io::Error::other(SIGNED_OUT));
        }
        // An empty folder to stand in, since Codex can read the one it runs in.
        let empty = home.join("empty");
        fs::create_dir_all(&empty)?;
        let relay = json!({
            "command": places.numo,
            "args": ["relay", setup.door],
            // A card can wait on the user for as long as they like.
            "tool_timeout_sec": 86400,
            "default_tools_approval_mode": "approve",
        });
        let started = server.call(
            "thread/start",
            json!({
                "cwd": empty,
                "baseInstructions": setup.prompt,
                "model": setup.model,
                "sandbox": "read-only",
                "approvalPolicy": "never",
                // Numo's own record is encrypted, so nothing else may keep a copy.
                "ephemeral": true,
                "config": { "mcp_servers": { SERVER: relay } },
            }),
        )?;
        let thread = started["thread"]["id"].as_str().unwrap_or_default().to_owned();
        let effort = setup.effort.map(str::to_owned);
        let turn = Arc::new(Mutex::new(Turn { thread, effort, ..Turn::default() }));
        let turns = turn.clone();
        server.listen(move |message, reply| {
            // Codex asking leave to do something of its own: the answer is always no.
            if let (Some(id), Some(_)) = (message.get("id"), message.get("method")) {
                let no = json!({ "code": -32601, "message": "Numo doesn't allow that." });
                return reply(json!({ "id": id, "error": no }));
            }
            if turns.lock().unwrap().heard(message, reply)
                && let Some(event) = parse(message)
            {
                on_event(event);
            }
        });
        Ok(Self { server, turn })
    }

    // Whether this started a new turn, rather than steering the one that's running.
    pub fn send(&mut self, text: &str) -> io::Result<bool> {
        let Some(message) = self.turn.lock().unwrap().send(text) else { return Ok(false) };
        let opened = message["method"] == "turn/start";
        self.server.write(message)?;
        Ok(opened)
    }
}

fn parse(message: &Value) -> Option<Event> {
    let params = &message["params"];
    match message["method"].as_str() {
        None if message.get("error").is_some() => Some(Event::TurnFailed(
            message["error"]["message"].as_str().unwrap_or("ChatGPT refused that.").into(),
        )),
        Some("numo/closed") => Some(Event::Closed("Codex stopped.".into())),
        Some("item/started") if params["item"]["type"] == "agentMessage" => Some(Event::Paragraph),
        Some("account/rateLimits/updated") => Some(Event::Usage(limits(&params["rateLimits"]))),
        Some("item/agentMessage/delta") => Some(Event::Text(params["delta"].as_str()?.into())),
        Some("turn/completed") => match params["turn"]["status"].as_str() {
            Some("completed") => Some(Event::TurnDone),
            Some("interrupted") => Some(Event::TurnFailed("Stopped.".into())),
            _ => Some(Event::TurnFailed(
                params["turn"]["error"]["message"]
                    .as_str()
                    .unwrap_or("ChatGPT couldn't finish that reply.")
                    .into(),
            )),
        },
        _ => None,
    }
}

#[cfg(not(windows))]
fn open(url: &str) -> io::Result<()> {
    Command::new("open").arg(url).status().map(drop)
}

// Not `cmd /c start`, which would cut the address at its first `&`.
#[cfg(windows)]
fn open(url: &str) -> io::Result<()> {
    Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).status().map(drop)
}

// `codex app-server`, which speaks JSON one line at a time.
struct Server {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    messages: Option<Receiver<Value>>,
    next: u64,
}

impl Server {
    fn start(codex: &Path, home: &Path) -> io::Result<Self> {
        make_private(home)?;
        let mut command = Command::new(codex);
        command.arg("app-server");
        for feature in OFF {
            command.args(["--disable", feature]);
        }
        command.args(["-c", "web_search=\"disabled\""]).env("CODEX_HOME", home);
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().expect("stdin is piped")));
        let stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
        // Read on its own thread, so a request can give up on a Codex that has gone quiet.
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                let message = serde_json::from_str(&line).unwrap_or_default();
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let mut server = Self { child, stdin, messages: Some(messages), next: 0 };
        let me = json!({ "name": "numo", "title": "Numo", "version": env!("CARGO_PKG_VERSION") });
        let capabilities = json!({ "experimentalApi": true });
        server.call("initialize", json!({ "clientInfo": me, "capabilities": capabilities }))?;
        server.write(json!({ "method": "initialized" }))?;
        Ok(server)
    }

    fn write(&self, message: Value) -> io::Result<()> {
        let mut stdin = self.stdin.lock().unwrap();
        writeln!(stdin, "{message}")?;
        stdin.flush()
    }

    // Waits for the answer, passing over anything else Codex says first.
    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next += 1;
        let id = self.next;
        self.write(json!({ "id": id, "method": method, "params": params }))?;
        let messages = self.messages.as_ref().expect("not listening yet");
        let deadline = Instant::now() + DEADLINE;
        loop {
            let mut message =
                match messages.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(message) => message,
                    Err(RecvTimeoutError::Timeout) => {
                        return Err(io::Error::other("Codex didn't answer in time."));
                    }
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err(io::Error::other("Codex stopped."));
                    }
                };
            if message["id"] != id || message.get("method").is_some() {
                continue;
            }
            return match message["error"]["message"].as_str() {
                Some(error) => Err(io::Error::other(error.to_owned())),
                None => Ok(message["result"].take()),
            };
        }
    }

    // Hands every later message to `on_message`, then one that says Codex has gone.
    fn listen(&mut self, on_message: impl Fn(&Value, &dyn Fn(Value)) + Send + 'static) {
        let messages = self.messages.take().expect("listens once");
        let stdin = self.stdin.clone();
        let reply = move |message: Value| {
            let mut stdin = stdin.lock().unwrap();
            _ = writeln!(stdin, "{message}").and_then(|()| stdin.flush());
        };
        thread::spawn(move || {
            for message in messages {
                on_message(&message, &reply);
            }
            on_message(&json!({ "method": "numo/closed" }), &reply);
        });
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_mid_turn_steers_it() {
        let mut turn = Turn { thread: "t".into(), ..Turn::default() };
        let sent = std::cell::RefCell::new(Vec::new());
        let send = |message: Value| sent.borrow_mut().push(message);
        let method = |message: &Value| message["method"].as_str().unwrap_or_default().to_owned();

        let start = turn.send("sort the receipts").unwrap();
        assert_eq!(method(&start), "turn/start");
        assert_eq!(turn.send("only March"), None, "waits for the turn's id");
        let started = json!({"method":"turn/started","params":{"turn":{"id":"a"}}});
        assert!(!turn.heard(&started, &send));
        let steer = sent.borrow_mut().remove(0);
        assert_eq!(method(&steer), "turn/steer");
        assert_eq!(steer["params"]["expectedTurnId"], "a");
        assert!(!turn.heard(&json!({"id": start["id"], "result":{"turn":{"id":"a"}}}), &send));
        assert!(sent.borrow().is_empty(), "the answer and the notice start one turn");

        let late =
            json!({"method":"turn/completed","params":{"turn":{"id":"old","status":"completed"}}});
        assert!(!turn.heard(&late, &send), "an old turn's ending is ignored");
        assert_eq!(turn.active.as_deref(), Some("a"));

        let missed = json!({"id": steer["id"], "error":{"message":"no active turn"}});
        assert!(!turn.heard(&missed, &send));
        let again = sent.borrow_mut().remove(0);
        assert_eq!(method(&again), "turn/start", "a steer that missed starts the next turn");
        assert_eq!(again["params"]["input"][0]["text"], "only March");
        assert_ne!(again["id"], start["id"], "every request has its own id");

        let done =
            json!({"method":"turn/completed","params":{"turn":{"id":"b","status":"completed"}}});
        turn.heard(&json!({"method":"turn/started","params":{"turn":{"id":"b"}}}), &send);
        assert!(turn.heard(&done, &send));
        assert_eq!(turn.active, None);
    }

    #[test]
    fn reads_the_stream() {
        let cases = [
            (json!({"method":"item/started","params":{"item":{"type":"userMessage"}}}), None),
            (
                json!({"method":"item/started","params":{"item":{"type":"agentMessage"}}}),
                Some(Event::Paragraph),
            ),
            (
                json!({"method":"item/agentMessage/delta","params":{"delta":"hi"}}),
                Some(Event::Text("hi".into())),
            ),
            (
                json!({"method":"turn/completed","params":{"turn":{"status":"completed"}}}),
                Some(Event::TurnDone),
            ),
            (
                json!({"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"Usage limit reached"}}}}),
                Some(Event::TurnFailed("Usage limit reached".into())),
            ),
            (
                json!({"id":"start-1","error":{"message":"model not found"}}),
                Some(Event::TurnFailed("model not found".into())),
            ),
            (json!({"id":"start-1","result":{}}), None),
            (
                json!({"method":"account/rateLimits/updated","params":{"rateLimits":{"primary":{"usedPercent":4,"windowDurationMins":43200,"resetsAt":9},"secondary":null}}}),
                Some(Event::Usage(vec![Limit {
                    window: "Month".into(),
                    used: 0.04,
                    resets: Some(9),
                }])),
            ),
            (json!({"method":"something/new"}), None),
        ];
        for (message, expected) in cases {
            assert_eq!(parse(&message), expected, "{message}");
        }
    }
}
