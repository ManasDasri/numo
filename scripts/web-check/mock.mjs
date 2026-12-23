import http from "node:http";
import fs from "node:fs";
const log = [];
const sse = (res, content, stop) => {
  res.writeHead(200, { "content-type": "text/event-stream", "access-control-allow-origin": "*" });
  const send = (type, data) => res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  send("message_start", { message: { id: "msg_x", type: "message", role: "assistant", content: [], model: "m", stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } });
  content.forEach((block, index) => {
    if (block.type === "text") {
      send("content_block_start", { index, content_block: { type: "text", text: "" } });
      for (const piece of block.text.match(/.{1,12}/g)) send("content_block_delta", { index, delta: { type: "text_delta", text: piece } });
    } else {
      send("content_block_start", { index, content_block: { type: "tool_use", id: block.id, name: block.name, input: {} } });
      send("content_block_delta", { index, delta: { type: "input_json_delta", partial_json: JSON.stringify(block.input) } });
    }
    send("content_block_stop", { index });
  });
  send("message_delta", { delta: { stop_reason: stop, stop_sequence: null }, usage: { output_tokens: 5 } });
  send("message_stop", {});
  res.end();
};
const tool = (id, name, input) => ({ type: "tool_use", id, name, input });
http.createServer((req, res) => {
  if (req.method === "OPTIONS") { res.writeHead(204, { "access-control-allow-origin": "*", "access-control-allow-headers": "*", "access-control-allow-methods": "POST" }); return res.end(); }
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    const json = JSON.parse(body);
    log.push({ headers: req.headers, body: json });
    fs.writeFileSync(process.argv[2], JSON.stringify(log, null, 1));
    const last = json.messages.at(-1);
    const results = Array.isArray(last.content) ? last.content.filter((b) => b.type === "tool_result") : [];
    const lead = json.system.startsWith("You are Numo");
    if (lead && last.content === "Also add April") return sse(res, [{ type: "text", text: "April is next." }], "end_turn");
    if (lead && !results.length) return sse(res, [{ type: "text", text: "Let me get Receipts on it." }, tool("t1", "delegate", { bot: "Receipts", task: "List the files, read march.csv, and save a summary." })], "tool_use");
    if (lead) return sse(res, [{ type: "text", text: "Receipts found two receipts in March, **300** in total, and saved a summary." }], "end_turn");
    const step = json.messages.filter((m) => m.role === "assistant").length;
    if (step === 0) return sse(res, [tool("h1", "list_files", { path: "" })], "tool_use");
    if (step === 1) return sse(res, [tool("h2", "read_file", { path: ".env" })], "tool_use");
    if (step === 2) return sse(res, [tool("h3", "read_file", { path: "march.csv" })], "tool_use");
    if (step === 3) return sse(res, [tool("h4", "write_file", { path: "summary.txt", content: "March total: 300" })], "tool_use");
    return sse(res, [{ type: "text", text: `Two receipts, 300 in total. ${results[0]?.content}` }], "end_turn");
  });
}).listen(8790, () => console.log("mock on 8790"));
