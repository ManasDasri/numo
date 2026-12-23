#!/usr/bin/env python3
# Stands in for `codex app-server`. Replies "heard: <message>". A message ending in "slow" takes a
# second, so it can be steered; "fail" fails the turn; "crash now" exits. Before each new turn it
# also says an old one finished, which Numo must ignore.
import json, os, queue, sys, threading, time

args = sys.argv[1:]
assert args[0] == "app-server" and "--disable" in args and 'web_search="disabled"' in args
assert os.environ["CODEX_HOME"] != os.path.expanduser("~/.codex")

say = lambda message: print(json.dumps(message), flush=True)
notify = lambda method, params: say({"method": method, "params": params})
heard = queue.Queue()
threading.Thread(target=lambda: [heard.put(json.loads(line)) for line in sys.stdin] + [heard.put(None)], daemon=True).start()

turns, active, ends_at, ending = 0, None, None, None

def text_of(params):
    return "".join(part["text"] for part in params["input"] if part["type"] == "text")

def finish(status, error=None):
    global active, ends_at
    turn = {"id": active, "status": status}
    if error:
        turn["error"] = {"message": error}
    notify("turn/completed", {"threadId": "thread-1", "turn": turn})
    active, ends_at = None, None

while True:
    if ends_at and time.time() >= ends_at:
        finish(*ending)
    try:
        message = heard.get(timeout=0.05)
    except queue.Empty:
        continue
    if message is None:
        break
    method, params, id = message.get("method"), message.get("params", {}), message.get("id")
    if id is None:
        continue
    if method == "account/read":
        say({"id": id, "result": {"account": {"type": "chatgpt"}}})
    elif method == "thread/start":
        assert params["sandbox"] == "read-only" and params["approvalPolicy"] == "never" and params["ephemeral"]
        say({"id": id, "result": {"thread": {"id": "thread-1"}}})
    elif method == "turn/start":
        if turns:
            notify("turn/completed", {"threadId": "thread-1", "turn": {"id": f"turn-{turns}", "status": "completed"}})
        turns += 1
        active, text = f"turn-{turns}", text_of(params)
        say({"id": id, "result": {"turn": {"id": active}}})
        notify("turn/started", {"threadId": "thread-1", "turn": {"id": active}})
        if text.endswith("crash now"):
            sys.exit(1)
        notify("item/started", {"item": {"type": "agentMessage"}})
        notify("item/agentMessage/delta", {"delta": f"heard: {text}"})
        ending = ("failed", "The fake turn failed.") if text.endswith("fail") else ("completed",)
        ends_at = time.time() + (1.0 if text.endswith("slow") else 0)
    elif method == "turn/steer":
        if active and params["expectedTurnId"] == active:
            say({"id": id, "result": {"turnId": active}})
            notify("item/agentMessage/delta", {"delta": f" and: {text_of(params)}"})
        else:
            say({"id": id, "error": {"code": -32600, "message": "no turn is running"}})
    elif method == "turn/interrupt":
        say({"id": id, "result": {}})
        if active:
            finish("interrupted")
    else:
        say({"id": id, "result": {}})
