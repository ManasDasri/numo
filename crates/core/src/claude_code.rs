use std::{
    env, fs, io,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    thread,
};

use serde_json::{Value, json};

use crate::mcp::SERVER;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Paragraph,
    Text(String),
    TurnDone,
    TurnFailed(String),
    Closed(String),
    // The plan's limits, whenever the provider reports them.
    Usage(Vec<Limit>),
}

pub const CLAUDE: &str = "claude";
pub const CHATGPT: &str = "chatgpt";
pub const PROVIDERS: [(&str, &str); 2] = [(CLAUDE, "Claude"), (CHATGPT, "ChatGPT")];

// What the app offers for Claude. The first of each, empty, leaves it to the provider.
pub const MODELS: [(&str, &str); 4] =
    [("", "Default"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
pub const EFFORTS: [(&str, &str); 6] = [
    ("", "Default"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra high"),
    ("max", "Max"),
];

// How much of one of a plan's limits is used, from 0 to 1, and when it starts over.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Limit {
    pub window: String,
    pub used: f32,
    pub resets: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Account {
    NotInstalled,
    SignedOut,
    SignedIn,
}

const SIGN_IN: [&str; 2] = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"];

pub struct Places {
    pub home: PathBuf,
    pub numo: PathBuf,
    pub claude: PathBuf,
    // Only ChatGPT bots need it.
    pub codex: Option<PathBuf>,
    // Without one, Claude Code uses the plan it's signed in to.
    pub api_key: Option<String>,
}

pub struct Setup<'a> {
    pub provider: &'a str,
    pub door: &'a Path,
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    // The most one run may spend when an API key pays for it.
    pub dollars: u32,
}

pub fn find() -> io::Result<PathBuf> {
    find_program("claude")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Claude Code isn't installed."))
}

// Apps opened from Finder don't get the shell's PATH, so check the usual folders too.
#[cfg(not(windows))]
pub fn find_program(name: &str) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> =
        env::var_os("PATH").map(|path| env::split_paths(&path).collect()).unwrap_or_default();
    folders.extend(env::home_dir().map(|home| home.join(".local/bin")));
    folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    folders.into_iter().map(|folder| folder.join(name)).find(|path| path.is_file())
}

// The user's own install folders come first: Claude's installer, then npm's. After them only
// full paths from PATH, so a claude.cmd left in some relative folder is never picked up.
#[cfg(windows)]
pub fn find_program(name: &str) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> =
        env::home_dir().map(|home| home.join(".local").join("bin")).into_iter().collect();
    folders.extend(env::var_os("APPDATA").map(|data| PathBuf::from(data).join("npm")));
    let path = env::var_os("PATH").map(|path| env::split_paths(&path).collect::<Vec<_>>());
    folders.extend(path.unwrap_or_default().into_iter().filter(|folder| folder.is_absolute()));
    // A program ends in .exe, or in .cmd when npm installed it.
    let names = [format!("{name}.exe"), format!("{name}.cmd")];
    let mut paths = folders.iter().flat_map(|folder| names.iter().map(|name| folder.join(name)));
    paths.find(|path| path.is_file())
}

// A key left over in the user's shell would quietly bill it instead of their plan.
fn plan_only(command: &mut Command) -> &mut Command {
    SIGN_IN.iter().fold(command, |command, name| command.env_remove(name))
}

pub fn account() -> Account {
    let Ok(claude) = find() else { return Account::NotInstalled };
    let status = plan_only(Command::new(claude).args(["auth", "status"])).output();
    let signed_in = status
        .ok()
        .and_then(|status| serde_json::from_slice::<Value>(&status.stdout).ok())
        .is_some_and(|status| status["loggedIn"] == true);
    if signed_in { Account::SignedIn } else { Account::SignedOut }
}

// Claude Code's own sign-in, which opens the browser. Dropping it cancels.
pub struct SignIn(Child);

impl SignIn {
    pub fn start() -> io::Result<Self> {
        let mut command = Command::new(find()?);
        command.args(["auth", "login"]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        Ok(Self(command.spawn()?))
    }

    pub fn finished(&mut self) -> io::Result<bool> {
        match self.0.try_wait()? {
            None => Ok(false),
            Some(status) if status.success() => Ok(true),
            Some(_) => Err(io::Error::other("Sign-in didn't finish.")),
        }
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        _ = self.0.kill();
        _ = self.0.wait();
    }
}

// One running conversation. Dropping it stops Claude Code.
pub struct Session {
    child: Child,
    stdin: ChildStdin,
    // Where the prompt was written, on Windows, so it goes when the session does.
    prompt: Option<PathBuf>,
}

impl Session {
    pub fn start(
        places: &Places,
        setup: &Setup,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let server = json!({ "command": places.numo, "args": ["relay", setup.door] });
        let servers = json!({ "mcpServers": { SERVER: server } });
        let mut command = Command::new(&places.claude);
        command
            .args(["-p", "--verbose", "--include-partial-messages"])
            .args(["--input-format", "stream-json", "--output-format", "stream-json"])
            .args(["--replay-user-messages"])
            // Only Numo's tools: none of Claude Code's own, and no user settings.
            .args(["--tools", "", "--setting-sources", "", "--strict-mcp-config"])
            .args(["--disable-slash-commands", "--permission-mode", "dontAsk"])
            .args(["--allowedTools", &format!("mcp__{SERVER}")])
            .args(["--mcp-config", &servers.to_string()])
            // Numo's own record is encrypted, so nothing else may keep a copy.
            .args(["--no-session-persistence"])
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            // A card can wait on the user for as long as they like.
            .env("MCP_TOOL_TIMEOUT", "86400000")
            .current_dir(&places.home);
        // Windows caps a command line at 32K, and a .cmd can't take an argument with line breaks.
        let prompt = if cfg!(windows) {
            let file = setup.door.with_extension("prompt");
            fs::write(&file, setup.prompt)?;
            command.arg("--system-prompt-file").arg(&file);
            Some(file)
        } else {
            command.args(["--system-prompt", setup.prompt]);
            None
        };
        // Never as an argument, where other programs could read it.
        if let Some(key) = &places.api_key {
            command.env(SIGN_IN[0], key).env_remove(SIGN_IN[1]);
            command.args(["--max-budget-usd", &setup.dollars.to_string()]);
        } else {
            plan_only(&mut command);
        }
        if let Some(model) = setup.model {
            command.args(["--model", model]);
        }
        if let Some(effort) = setup.effort {
            command.args(["--effort", effort]);
        }
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let mut stderr = child.stderr.take().expect("stderr is piped");
        // Drained separately, so a full pipe can't hang the session.
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            _ = stderr.read_to_end(&mut text);
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        thread::spawn(move || {
            let mut heard = 0;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                events(&line, &mut heard).into_iter().for_each(&on_event);
            }
            let details = errors.join().unwrap_or_default();
            let stopped = if details.is_empty() { "Claude Code stopped.".into() } else { details };
            on_event(Event::Closed(stopped));
        });
        Ok(Self { child, stdin, prompt })
    }

    pub fn send(&mut self, text: &str) -> io::Result<()> {
        let message = json!({ "type": "user", "message": { "role": "user", "content": text } });
        writeln!(self.stdin, "{message}")?;
        self.stdin.flush()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
        if let Some(prompt) = &self.prompt {
            _ = fs::remove_file(prompt);
        }
    }
}

// A message sent mid-turn is folded into that turn, so one result can answer several messages.
// Claude Code echoes each message as it takes it in, which counts them.
fn events(line: &str, heard: &mut usize) -> Vec<Event> {
    let replay = |line| serde_json::from_str::<Value>(line).is_ok_and(|m| m["isReplay"] == true);
    if line.contains("isReplay") && replay(line) {
        *heard += 1;
        return Vec::new();
    }
    match parse(line) {
        Some(Event::TurnDone) => vec![Event::TurnDone; std::mem::take(heard).max(1)],
        event => event.into_iter().collect(),
    }
}

fn parse(line: &str) -> Option<Event> {
    let message: Value = serde_json::from_str(line).ok()?;
    let event = &message["event"];
    match (message["type"].as_str()?, event["type"].as_str()) {
        ("stream_event", Some("content_block_start"))
            if event["content_block"]["type"] == "text" =>
        {
            Some(Event::Paragraph)
        }
        ("stream_event", Some("content_block_delta")) if event["delta"]["type"] == "text_delta" => {
            Some(Event::Text(event["delta"]["text"].as_str()?.into()))
        }
        ("result", _) if message["subtype"] == "error_max_budget_usd" => Some(Event::TurnFailed(
            "Numo reached its spending limit. Say \"carry on\" to spend that much again.".into(),
        )),
        ("result", _) if message["api_error_status"] == 401 => Some(Event::TurnFailed(
            "Claude didn't accept your sign-in. You can change it in the Numo menu.".into(),
        )),
        ("result", _) if message["is_error"] == true => {
            let reason = message["result"].as_str().or(message["errors"][0].as_str());
            Some(Event::TurnFailed(reason.unwrap_or("Claude couldn't finish that reply.").into()))
        }
        ("result", _) => Some(Event::TurnDone),
        ("rate_limit_event", _) => {
            // Sorted, so the 5-hour window always comes before the week.
            let mut windows: Vec<_> =
                message["rate_limit_info"]["unifiedWindows"].as_object()?.iter().collect();
            windows.sort_by_key(|(name, _)| *name);
            let limits = windows.into_iter().map(|(name, window)| Limit {
                window: match name.as_str() {
                    "five_hour" => "5 hours".into(),
                    "seven_day" => "Week".into(),
                    other => other.replace("seven_day_", "Week, ").replace('_', " "),
                },
                used: window["utilization"].as_f64().unwrap_or_default() as f32,
                resets: window["resetsAt"].as_i64(),
            });
            Some(Event::Usage(limits.collect()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_stream() {
        let cases = [
            (r#"{"type":"system","subtype":"init","session_id":"s1"}"#, None),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}"#,
                Some(Event::Paragraph),
            ),
            (
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#,
                Some(Event::Text("hi".into())),
            ),
            (r#"{"type":"result","is_error":false,"result":"hi"}"#, Some(Event::TurnDone)),
            (
                r#"{"type":"result","is_error":true,"result":"limit reached"}"#,
                Some(Event::TurnFailed("limit reached".into())),
            ),
            (
                r#"{"type":"result","is_error":true,"errors":["No conversation found"]}"#,
                Some(Event::TurnFailed("No conversation found".into())),
            ),
            (
                r#"{"type":"result","subtype":"error_max_budget_usd","is_error":true,"errors":["Reached"]}"#,
                Some(Event::TurnFailed(
                    "Numo reached its spending limit. Say \"carry on\" to spend that much again."
                        .into(),
                )),
            ),
            (
                r#"{"type":"result","is_error":true,"api_error_status":401,"result":"Invalid API key"}"#,
                Some(Event::TurnFailed(
                    "Claude didn't accept your sign-in. You can change it in the Numo menu.".into(),
                )),
            ),
            (
                r#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"seven_day":{"utilization":0.04,"resetsAt":20},"five_hour":{"utilization":0.25,"resetsAt":10}}}}"#,
                Some(Event::Usage(vec![
                    Limit { window: "5 hours".into(), used: 0.25, resets: Some(10) },
                    Limit { window: "Week".into(), used: 0.04, resets: Some(20) },
                ])),
            ),
            (r#"{"type":"assistant","message":{}}"#, None),
            (r#"{"type":"something_new"}"#, None),
            ("not json", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse(line), expected, "{line}");
        }
    }

    #[test]
    fn one_result_answers_every_message_it_took_in() {
        let said = |text| {
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":"{text}"}},"isReplay":true}}"#
            )
        };
        let done = r#"{"type":"result","is_error":false,"result":"ok"}"#;
        let tool = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"a"}]}}"#;
        let mut heard = 0;
        let mut ended = |lines: &[&str]| {
            lines
                .iter()
                .flat_map(|line| events(line, &mut heard))
                .filter(|e| *e == Event::TurnDone)
                .count()
        };
        // Folded in mid-turn: one result for two messages.
        assert_eq!(ended(&[&said("sort them"), tool, &said("by name"), done]), 2);
        // Its own turn: a result each.
        assert_eq!(ended(&[&said("sort them"), done]), 1);
        assert_eq!(ended(&[&said("by name"), done]), 1);
        // A result with nothing echoed still ends its turn.
        assert_eq!(ended(&[done]), 1);
    }
}
