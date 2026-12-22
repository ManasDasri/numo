use std::{
    fs, io,
    io::{BufRead, BufReader, Lines, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use serde_json::{Value, json};

use crate::{
    claude_code::{Account, Event, Limit, Places, Setup, find_program},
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
        Command::new("open").arg(url).status()?;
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
    thread: String,
    effort: Option<String>,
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
        server.listen(move |message, reply| {
            // Codex asking leave to do something of its own: the answer is always no.
            if let (Some(id), Some(_)) = (message.get("id"), message.get("method")) {
                let no = json!({ "code": -32601, "message": "Numo doesn't allow that." });
                return reply(json!({ "id": id, "error": no }));
            }
            if let Some(event) = parse(message) {
                on_event(event);
            }
        });
        let effort = setup.effort.map(str::to_owned);
        Ok(Self { server, thread, effort })
    }

    pub fn send(&mut self, text: &str) -> io::Result<()> {
        let input = [json!({ "type": "text", "text": text })];
        let turn = json!({ "threadId": self.thread, "input": input, "effort": self.effort });
        self.server.write(json!({ "id": "turn", "method": "turn/start", "params": turn }))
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

// `codex app-server`, which speaks JSON one line at a time.
struct Server {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    lines: Option<Lines<BufReader<ChildStdout>>>,
    next: u64,
}

impl Server {
    fn start(codex: &Path, home: &Path) -> io::Result<Self> {
        fs::create_dir_all(home)?;
        fs::set_permissions(home, fs::Permissions::from_mode(0o700))?;
        let mut command = Command::new(codex);
        command.arg("app-server");
        for feature in OFF {
            command.args(["--disable", feature]);
        }
        command.args(["-c", "web_search=\"disabled\""]).env("CODEX_HOME", home);
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().expect("stdin is piped")));
        let lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
        let mut server = Self { child, stdin, lines: Some(lines), next: 0 };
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
        for line in self.lines.as_mut().expect("not listening yet") {
            let mut message: Value = serde_json::from_str(&line?).unwrap_or_default();
            if message["id"] != id || message.get("method").is_some() {
                continue;
            }
            return match message["error"]["message"].as_str() {
                Some(error) => Err(io::Error::other(error.to_owned())),
                None => Ok(message["result"].take()),
            };
        }
        Err(io::Error::other("Codex stopped."))
    }

    // Hands every later message to `on_message`, then one that says Codex has gone.
    fn listen(&mut self, on_message: impl Fn(&Value, &dyn Fn(Value)) + Send + 'static) {
        let lines = self.lines.take().expect("listens once");
        let stdin = self.stdin.clone();
        let reply = move |message: Value| {
            let mut stdin = stdin.lock().unwrap();
            _ = writeln!(stdin, "{message}").and_then(|()| stdin.flush());
        };
        thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    on_message(&message, &reply);
                }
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
                json!({"id":"turn","error":{"message":"model not found"}}),
                Some(Event::TurnFailed("model not found".into())),
            ),
            (json!({"id":"turn","result":{}}), None),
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
