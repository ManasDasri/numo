#!/usr/bin/env python3
# Stands in for Claude Code. Each message is a list of tool calls to make, in JSON.
import json, os, re, socket, sys

args = sys.argv[1:]
option = lambda name: args[args.index(name) + 1] if name in args else None
say = lambda message: print(json.dumps(message), flush=True)
text = lambda words: say({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": words}}})

assert "--no-session-persistence" in args and os.environ["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"]
path = json.loads(option("--mcp-config"))["mcpServers"]["numo"]["args"][1]
if os.name == "nt":
    # On Windows the door is a local port, named in the file with its password.
    address, password = open(path).read().split()
    host, port = address.rsplit(":", 1)
    door = socket.create_connection((host, int(port)))
    door.sendall((password + "\n").encode())
else:
    door = socket.socket(socket.AF_UNIX)
    door.connect(path)
replies = door.makefile()

def call(name, arguments):
    request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
    door.sendall((json.dumps(request) + "\n").encode())
    result = json.loads(replies.readline())["result"]
    return ("ERROR " if result["isError"] else "") + result["content"][0].get("text", "<image>")

def call_together(calls):
    for number, (name, arguments) in enumerate(calls):
        request = {"jsonrpc": "2.0", "id": number, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
        door.sendall((json.dumps(request) + "\n").encode())
    return " ".join(json.loads(replies.readline())["result"]["content"][0]["text"] for _ in calls)

for line in sys.stdin:
    say({"type": "system", "subtype": "init", "session_id": "session-1"})
    message = json.loads(line)["message"]["content"]
    if message.endswith("wait for instruction"):
        instruction = json.loads(next(sys.stdin))["message"]["content"]
        call("report", {"findings": instruction, "evidence": []})
        continue
    calls = re.search(r"^\[\[.*\]\]$", message, re.M)
    for name, arguments in json.loads(calls[0]) if calls else []:
        text((call_together(arguments) if name == "together" else call(name, arguments)) + "\n")
    if not calls:
        key = os.environ.get("ANTHROPIC_API_KEY")
        text("heard: " + message)
        if message.endswith("crash now"):
            sys.exit(1)
        if "how much is left" in message:
            say({"type": "rate_limit_event", "rate_limit_info": {"unifiedWindows": {"five_hour": {"utilization": 0.25, "resetsAt": 100}}}})
        if "which model" in message:
            text(f" (model {option('--model')}, effort {option('--effort')})")
        if "pay" in message:
            text(f" ({key}, {option('--max-budget-usd')} dollars)" if key else " (plan)")
    say({"type": "result", "is_error": False})
