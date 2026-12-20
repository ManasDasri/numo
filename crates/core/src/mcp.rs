use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

use crate::tools::Workspace;

pub const SERVER_NAME: &str = "numo";

pub fn serve(workspace: &Workspace, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle(workspace, &request),
            Err(_) => Some(error(Value::Null, -32700, "invalid JSON")),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn handle(workspace: &Workspace, request: &Value) -> Option<Value> {
    // No id means a notification, which never gets a reply.
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match request["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": [{
            "name": "list_folder",
            "description": "List the files and folders inside the folder the user picked.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": {
                    "type": "string",
                    "description": "Path relative to the picked folder. Leave out for the folder itself.",
                }},
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": true },
        }]}),
        "tools/call" => {
            if params["name"] != "list_folder" {
                return Some(error(id, -32602, "unknown tool"));
            }
            let path = match &params["arguments"]["path"] {
                Value::Null => "",
                Value::String(path) => path,
                _ => return Some(error(id, -32602, "path must be a string")),
            };
            let (text, is_error) = match workspace.list_folder(path) {
                Ok(listing) => (listing, false),
                Err(problem) => (problem.to_string(), true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        _ => return Some(error(id, -32601, "unknown method")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_requests_and_survives_bad_ones() {
        let root = std::env::temp_dir().join(format!("numo-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("invoice.pdf"), "x").unwrap();
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_folder","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_folder","arguments":{"path":"/etc"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"run_shell"}}"#,
            "not json",
        ]
        .join("\n");

        let mut output = Vec::new();
        serve(&Workspace::open(&root).unwrap(), input.as_bytes(), &mut output).unwrap();
        let replies: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(replies.len(), 5, "the notification gets no reply");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[1]["result"]["content"][0]["text"], "invoice.pdf (1 bytes)");
        assert_eq!(replies[2]["result"]["isError"], true);
        assert_eq!(replies[3]["error"]["code"], -32602);
        assert_eq!(replies[4]["error"]["code"], -32700);
        std::fs::remove_dir_all(root).unwrap();
    }
}
