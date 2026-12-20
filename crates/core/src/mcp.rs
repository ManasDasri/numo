use std::{
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
    thread,
};

use serde_json::{Value, json};

use crate::read::Content;

pub const SERVER: &str = "numo";

pub type Outcome = Result<Content, String>;
type Call = dyn Fn(&str, &Value) -> Outcome + Send + Sync;

// What one bot may do. Each bot gets its own, so a helper can't borrow the lead's.
pub struct Tools {
    pub list: Value,
    pub call: Box<Call>,
}

pub fn serve(
    tools: Arc<Tools>,
    input: impl BufRead,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    let output = Arc::new(Mutex::new(output));
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            reply(&output, &error(Value::Null, -32700, "invalid JSON"));
            continue;
        };
        // Calls can wait on a person or a helper, so each runs on its own.
        let (tools, output) = (tools.clone(), output.clone());
        if request["method"] == "tools/call" {
            thread::spawn(move || answer(&tools, &request, &output));
        } else {
            answer(&tools, &request, &output);
        }
    }
    Ok(())
}

fn answer(tools: &Tools, request: &Value, output: &Mutex<impl Write>) {
    // No id means a notification, which never gets a reply.
    let Some(id) = request.get("id").cloned() else { return };
    let params = &request["params"];
    let result = match request["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools.list }),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            let outcome = (tools.call)(name, &params["arguments"]);
            let failed = outcome.is_err();
            let content = match outcome {
                Ok(Content::Text(text)) | Err(text) => json!({ "type": "text", "text": text }),
                Ok(Content::Jpeg(data)) => {
                    json!({ "type": "image", "data": data, "mimeType": "image/jpeg" })
                }
            };
            json!({ "content": [content], "isError": failed })
        }
        _ => return reply(output, &error(id, -32601, "unknown method")),
    };
    reply(output, &json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

// A failed write means the bot has gone, and there's nobody left to tell.
fn reply(output: &Mutex<impl Write>, message: &Value) {
    let mut output = output.lock().unwrap();
    _ = writeln!(output, "{message}").and_then(|()| output.flush());
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
