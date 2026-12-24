import Anthropic from "./vendor/anthropic.js";

const $ = (selector) => document.querySelector(selector);
const COLORS = ["", "#2E6BFF", "#7A4DFF", "#E14FBF", "#F7504A", "#FF8126", "#E9A100", "#2BAF59", "#0FA8A0", "#9A6A4A"];
const LEAD = { id: "numo", name: "Numo", role: "Runs the team: talks with you and hands work to the right bot.", shape: 0, color: 0 };
const STARTERS = ["Receipts", "Researcher", "Code fixer"];
const MAX_TURNS = 24;
const MAX_READ = 200_000;
// Words a sentence doesn't end on, so a pause after one gets more time.
const UNFINISHED = new Set("and but so or because the a an to of for with in on at by from my your our their is are was were if then that which who uh um er like also".split(" "));

const store = {
  get: (name, fallback) => { try { return JSON.parse(localStorage.getItem(`numo.${name}`)) ?? fallback; } catch { return fallback; } },
  set: (name, value) => { try { localStorage.setItem(`numo.${name}`, JSON.stringify(value)); } catch {} },
};
let drawings = [];
let library = [];
let bots = store.get("bots", null);
let settings = { lead: "claude-opus-5-6", helper: "claude-sonnet-5-6", voice: "", ...store.get("settings", {}) };
let open = "numo";
let folder = null;
let client = null;
const busy = new Set();
// Typed while a bot works, by bot. Each goes in once that bot is done and open.
const typed = new Map();
const sendTyped = () => {
  if (busy.has(open) || !typed.has(open)) return;
  const next = typed.get(open);
  typed.delete(open);
  send(next);
};
// Each bot's chat: lines to show, and the conversation as the API sees it.
const chats = store.get("chats", {});
const chat = (id) => (chats[id] ??= { lines: [], messages: [] });
const save = () => {
  for (const id in chats) {
    chats[id].lines = chats[id].lines.slice(-120);
    // Trim only at a plain user message, so a tool call never loses its result.
    const messages = chats[id].messages;
    const keep = messages.findIndex((m, i) => i >= messages.length - 40 && m.role === "user" && typeof m.content === "string");
    if (keep > 0) chats[id].messages = messages.slice(keep);
  }
  store.set("chats", chats);
  store.set("bots", bots);
};

// A lantern bot: only the core takes the colour; a black bot's core glows white.
const face = (spot, bot) => {
  if (!drawings.length) return;
  spot.innerHTML = drawings[bot.shape] ?? drawings[0];
  spot.querySelectorAll("path")[1]?.setAttribute("fill", COLORS[bot.color] || "#F2F2F2");
};
const newFace = (bot) => { const spot = document.createElement("i"); spot.className = "face"; face(spot, bot); return spot; };
const byId = (id) => bots.find((bot) => bot.id === id);
const byName = (name) => bots.find((bot) => bot.name.toLowerCase() === String(name).trim().toLowerCase());

// Markdown, the small part bots use, from escaped text only.
const escape = (text) => text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
function markdown(text) {
  const inline = (line) => escape(line).replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>");
  const out = [];
  let list = null, code = null;
  for (const line of text.split("\n")) {
    if (line.startsWith("```")) {
      if (code) { out.push(`<pre><code>${escape(code.join("\n"))}</code></pre>`); code = null; } else code = [];
      continue;
    }
    if (code) { code.push(line); continue; }
    const item = line.match(/^\s*[-*] (.*)/);
    if (item) { (list ??= []).push(`<li>${inline(item[1])}</li>`); continue; }
    if (list) { out.push(`<ul>${list.join("")}</ul>`); list = null; }
    if (line.trim()) out.push(`<p>${inline(line)}</p>`);
  }
  if (list) out.push(`<ul>${list.join("")}</ul>`);
  if (code) out.push(`<pre><code>${escape(code.join("\n"))}</code></pre>`);
  return out.join("");
}

// The folder the user opened, reached only through the browser's own picker.
const partsOf = (path) => {
  const list = String(path ?? "").split("/").filter((part) => part && part !== ".");
  if (list.some((part) => part === ".." || part.includes("\\"))) throw new Error("That path leaves the folder.");
  if (list.some((part) => part.startsWith("."))) throw new Error("Hidden files and folders are off limits.");
  return list;
};
async function walk(path, create = false) {
  const parts = partsOf(path);
  let dir = folder;
  for (const part of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(part, { create });
  return { dir, name: parts.at(-1) };
}
async function listFiles(path) {
  let dir = folder;
  for (const part of partsOf(path)) dir = await dir.getDirectoryHandle(part);
  const names = [];
  for await (const [name, handle] of dir.entries()) {
    if (name.startsWith(".")) continue;
    names.push(handle.kind === "directory" ? `${name}/` : name);
    if (names.length >= 300) { names.push("…and more"); break; }
  }
  return names.sort().join("\n") || "(empty)";
}
async function readFile(path) {
  const { dir, name } = await walk(path);
  const file = await (await dir.getFileHandle(name)).getFile();
  if (file.size > MAX_READ) return `${path} is ${Math.round(file.size / 1000)} KB, too big to read here.`;
  const text = await file.text();
  return text.includes("\u0000") ? `${path} isn't a text file.` : text;
}
async function writeFile(path, content) {
  const { dir, name } = await walk(path, true);
  const writable = await (await dir.getFileHandle(name, { create: true })).createWritable();
  await writable.write(content);
  await writable.close();
}

const FILE_TOOLS = [
  { name: "list_files", description: "List what's in a folder inside the user's open folder. Folders end in /.", input_schema: { type: "object", properties: { path: { type: "string", description: "Relative path, empty for the top." } } } },
  { name: "read_file", description: "Read a text file in the user's open folder.", input_schema: { type: "object", properties: { path: { type: "string" } }, required: ["path"] } },
  { name: "write_file", description: "Save a text file in the user's open folder. The user is shown the change and must approve it first.", input_schema: { type: "object", properties: { path: { type: "string" }, content: { type: "string" } }, required: ["path", "content"] } },
];
const DELEGATE = { name: "delegate", description: "Hand a focused piece of work to one bot on the team and get its report back. Give it everything it needs in the task.", input_schema: { type: "object", properties: { bot: { type: "string", description: "The bot's name." }, task: { type: "string" } }, required: ["bot", "task"] } };

function system(bot, spoken) {
  const lead = bot.id === "numo";
  const team = bots.filter((b) => b.id !== "numo").map((b) => `- ${b.name}: ${b.role}`).join("\n");
  return [
    lead
      ? `You are Numo, who runs a small team of bots for the user, in their browser. Talk with the user, decide what needs doing, and hand focused work to the right bot with the delegate tool, several in turn if needed. Then give one short, plain answer.\n\nThe team:\n${team || "(no other bots yet)"}`
      : `You are ${bot.name}, a bot on the user's Numo team. Your job: ${bot.role}`,
    folder
      ? `The user opened the folder "${folderName()}". Read before you answer about it, and quote the files when you report what's in them. Saving a file always asks the user first.`
      : "No folder is open, so you can't see the user's files. If the work needs them, ask the user to open a folder with the button at the top.",
    "Never say you read, checked or changed something you didn't. If you're unsure, say so.",
    spoken ? "This is a phone call: what you write is spoken aloud. Talk like a person on the phone, in one to three short sentences with contractions. No lists, tables, symbols or markdown. Say numbers the way people say them. A short yes, yeah, sure or go ahead answers the question you just asked, so act on it instead of asking again." : "",
  ].filter(Boolean).join("\n\n");
}

// One bot's turn: the model, the tools it asks for, and back again until it answers.
async function run(bot, ui, spoken) {
  const lead = bot.id === "numo";
  const model = lead ? settings.lead : settings.helper;
  const messages = ui.messages;
  const tools = [...(folder ? FILE_TOOLS : []), ...(lead && bots.length > 1 ? [DELEGATE] : [])];
  for (let turn = 0; turn < MAX_TURNS; turn++) {
    const stream = client.beta.messages.stream({
      model,
      max_tokens: 16000,
      system: system(bot, spoken),
      messages,
      ...(tools.length ? { tools } : {}),
      output_config: { effort: lead ? "medium" : "low" },
      // Opus models step aside for another model, picked by the server, when a request is refused.
      ...(model.startsWith("claude-opus") ? { betas: ["server-side-fallback-2026-07-01"], fallbacks: "default" } : {}),
    });
    stream.on("text", (text) => ui.text?.(text));
    const message = await stream.finalMessage();
    messages.push({ role: "assistant", content: message.content });
    if (message.stop_reason === "refusal") return ui.problem?.("Claude declined to answer that.");
    if (message.stop_reason !== "tool_use") return message.content.filter((b) => b.type === "text").map((b) => b.text).join("");
    const results = [];
    for (const call of message.content.filter((b) => b.type === "tool_use")) {
      results.push({ type: "tool_result", tool_use_id: call.id, ...(await tool(call, ui)) });
    }
    messages.push({ role: "user", content: results });
    ui.text?.("\n\n");
  }
  return ui.problem?.(`Stopped after ${MAX_TURNS} steps.`);
}

async function tool({ name, input }, ui) {
  const text = (value) => typeof value === "string";
  try {
    if (name === "list_files" && (input.path === undefined || text(input.path))) {
      ui.note?.(`Looked in ${input.path || folderName()}`);
      return { content: await listFiles(input.path) };
    }
    if (name === "read_file" && text(input.path)) {
      ui.note?.(`Read ${input.path}`);
      return { content: await readFile(input.path) };
    }
    if (name === "write_file" && text(input.path) && text(input.content)) {
      const exists = await walk(input.path).then(({ dir, name }) => dir.getFileHandle(name)).then(() => true, () => false);
      const yes = await ask(exists ? `Replace ${input.path}?` : `Save ${input.path} as a new file?`, input.content);
      if (!yes) return { content: "The user said no. Don't save it; ask what they'd like instead." };
      await writeFile(input.path, input.content);
      ui.note?.(`Saved ${input.path}`);
      return { content: "Saved." };
    }
    if (name === "delegate" && text(input.bot) && text(input.task)) {
      const helper = byName(input.bot);
      if (!helper || helper.id === "numo") return { content: `There's no bot called ${input.bot}.`, is_error: true };
      return { content: (await helperRun(helper, input.task)) || "(no report)" };
    }
    return { content: `Bad input for ${name}.`, is_error: true };
  } catch (error) {
    return { content: String(error.message || error), is_error: true };
  }
}

// A helper's job, shown in the lead's chat as one line that ends with its result.
async function helperRun(helper, task) {
  const line = noteLine(helper, `${helper.name} is on it`, true);
  setBusy(helper.id, true);
  try {
    const report = await run(helper, { messages: [{ role: "user", content: task }], note: (text) => (line.lastChild.textContent = `${helper.name}: ${text}`) }, false);
    line.classList.remove("working");
    line.lastChild.textContent = `${helper.name} is done`;
    const log = chat(helper.id);
    log.lines.push({ kind: "you", text: `From Numo: ${task}` }, { kind: "reply", text: report || "" });
    return report;
  } finally {
    setBusy(helper.id, false);
  }
}

// Asks before a change, in the chat, and waits for the user.
function ask(question, preview) {
  return new Promise((resolve) => {
    const card = document.createElement("div");
    card.className = "ask";
    const title = document.createElement("b");
    title.textContent = question;
    const shown = document.createElement("pre");
    shown.textContent = preview;
    const row = document.createElement("div");
    row.className = "row";
    const answer = (yes) => { row.remove(); title.textContent = `${question} ${yes ? "Yes." : "No."}`; resolve(yes); };
    for (const [label, yes] of [["Don't", false], ["Save it", true]]) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = yes ? "pill dark" : "pill";
      button.textContent = label;
      button.onclick = () => answer(yes);
      row.append(button);
    }
    card.append(title, shown, row);
    $("#log").append(card);
    card.scrollIntoView({ block: "end" });
    if (call) speak("I'd like to save a change. Have a look at the screen.");
  });
}

function noteLine(bot, text, working) {
  const line = document.createElement("div");
  line.className = `note${working ? " working" : ""}`;
  line.append(newFace(bot), document.createElement("span"));
  line.lastChild.textContent = text;
  $("#log").append(line);
  line.scrollIntoView({ block: "end" });
  return line;
}

function setBusy(id, on) {
  on ? busy.add(id) : busy.delete(id);
  renderBots();
  $("#call")?.classList.toggle("busy", busy.size > 0);
}

// Sends a message to the open bot and shows the reply as it comes.
async function send(text, spoken = false) {
  text = text.trim();
  if (!text || busy.has(open)) return;
  const bot = byId(open);
  const log = chat(bot.id);
  log.lines.push({ kind: "you", text });
  log.messages.push({ role: "user", content: text });
  $("#log .empty")?.remove();
  showLine({ kind: "you", text });
  // Text after a helper's lines or a question starts a new paragraph below them.
  let said = "", part = "", reply = null;
  setBusy(bot.id, true);
  try {
    const answer = await run(bot, {
      messages: log.messages,
      text: (delta) => {
        said += delta;
        if (!reply || reply !== $("#log").lastElementChild) {
          if (!delta.trim()) return;
          reply = document.createElement("div");
          reply.className = "reply";
          $("#log").append(reply);
          part = "";
        }
        part += delta;
        reply.innerHTML = markdown(part);
        reply.scrollIntoView({ block: "end" });
        if (spoken) voice.feed(delta);
      },
      note: (note) => noteLine(bot, note, false),
      problem: (problem) => { noteLine(bot, problem, false).classList.add("problem"); },
    }, spoken);
    log.lines.push({ kind: "reply", text: said || answer || "" });
  } catch (error) {
    const why = error?.status === 401 ? "Anthropic didn't accept the key. Check it in Settings." : error?.status === 429 ? "Anthropic says the key has hit its rate limit. Try again in a minute." : `Something went wrong: ${error?.message || error}`;
    noteLine(bot, why, false).classList.add("problem");
    log.lines.push({ kind: "problem", text: why });
    // A failed turn leaves the conversation as it was.
    while (log.messages.length && log.messages.at(-1).role !== "user") log.messages.pop();
    if (log.messages.at(-1)?.content === text) log.messages.pop();
  } finally {
    if (spoken) voice.flush();
    setBusy(bot.id, false);
    save();
    if (call?.queued) {
      const next = call.queued;
      call.queued = "";
      send(next, true);
    } else sendTyped();
  }
}

function showLine(line) {
  const bot = byId(open);
  if (line.kind === "you") {
    const you = document.createElement("div");
    you.className = "you";
    you.textContent = line.text;
    $("#log").append(you);
  } else if (line.kind === "reply") {
    const reply = document.createElement("div");
    reply.className = "reply";
    reply.innerHTML = markdown(line.text);
    $("#log").append(reply);
  } else noteLine(bot, line.text, false).classList.add("problem");
}

// Up top: Numo, then whoever is working. Three at most.
function renderBots() {
  const stage = bots.filter((bot) => bot.id === "numo" || busy.has(bot.id)).slice(0, 3);
  const button = (bot) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = `bot${busy.has(bot.id) ? " working" : ""}${stage.includes(bot) ? " tile" : ""}`;
    button.dataset.id = bot.id;
    button.setAttribute("aria-current", bot.id === open);
    const text = document.createElement("span");
    text.innerHTML = `<b></b><small></small>`;
    text.firstChild.textContent = bot.name;
    text.lastChild.textContent = bot.id === "numo" ? "Main bot" : bot.blurb || bot.role;
    button.append(newFace(bot), text);
    button.onclick = () => { if (call) return; open = bot.id; render(); sendTyped(); };
    return button;
  };
  const top = document.createElement("div");
  top.className = "stage";
  top.append(...stage.map(button));
  $("#bots").replaceChildren(top, ...bots.filter((bot) => !stage.includes(bot)).map(button));
}

function render() {
  renderBots();
  const bot = byId(open);
  face($("#head-face"), bot);
  $("#head-name").textContent = bot.name;
  $("#head-role").textContent = bot.id === "numo" ? "Runs the team" : bot.role;
  $("#message").placeholder = `Message ${bot.name}`;
  const log = $("#log");
  log.replaceChildren();
  const lines = chat(bot.id).lines;
  if (!lines.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.innerHTML = `<i class="face"></i><h2></h2><p></p><div class="tries"></div>`;
    face(empty.firstChild, bot);
    empty.querySelector("h2").textContent = bot.id === "numo" ? "What should the team do?" : `What should ${bot.name} do?`;
    empty.querySelector("p").textContent = folder ? `They can read and save files in ${folderName()}, after asking you.` : "Open a folder to let the team work on your files, or just ask. You can also call and talk.";
    for (const idea of bot.id === "numo" ? ["What's in this folder?", "Sort these receipts by month", "Sum up my notes, with quotes"] : [bot.role]) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "pill";
      button.textContent = idea.length > 60 ? `${idea.slice(0, 57)}…` : idea;
      button.onclick = () => send(idea);
      empty.querySelector(".tries").append(button);
    }
    log.append(empty);
  } else lines.forEach(showLine);
  log.scrollTop = log.scrollHeight;
}

// Calls: the browser hears, a pause ends the turn, and replies are read out sentence by sentence.
const Hearing = window.SpeechRecognition || window.webkitSpeechRecognition;
let call = null;
const voice = {
  pending: "",
  feed(delta) {
    this.pending += delta;
    const parts = this.pending.split(/(?<=[.!?])\s+/);
    this.pending = parts.pop();
    parts.forEach(speak);
  },
  flush() { if (this.pending.trim()) speak(this.pending); this.pending = ""; },
};
function pickVoice() {
  const voices = speechSynthesis.getVoices().filter((v) => v.lang.startsWith((navigator.language || "en").slice(0, 2)));
  return voices.find((v) => v.name === settings.voice) || voices.find((v) => /natural|premium|enhanced|neural/i.test(v.name)) || voices.find((v) => v.default) || voices[0];
}
function speak(text) {
  if (!call || !text.trim()) return;
  const utterance = new SpeechSynthesisUtterance(text.replace(/[*`#_|]/g, ""));
  utterance.voice = pickVoice() || null;
  utterance.rate = 1.04;
  utterance.onstart = () => { call.speaking = text; status("Speaking", text); };
  utterance.onend = () => { if (call && !speechSynthesis.pending) { call.speaking = ""; status(busy.size ? "Working" : "Listening", busy.size ? "Talk to add to the job." : "Go ahead, I'm listening."); } };
  speechSynthesis.speak(utterance);
}
const status = (words, caption) => { $("#call-status").textContent = words; $("#call-caption").textContent = caption; };
// A pause after a finished-sounding sentence ends the turn quickly; after "and" or "um" it waits.
const patience = (heard) => (UNFINISHED.has(heard.trim().toLowerCase().split(/\s+/).at(-1)?.replace(/[^a-z']/g, "")) ? 2600 : 1200);

function startCall() {
  if (!Hearing) return alertLine("Calls need a browser with speech recognition, like Chrome, Edge or Safari.");
  const hearing = new Hearing();
  hearing.continuous = true;
  hearing.interimResults = true;
  hearing.lang = navigator.language || "en-US";
  call = { hearing, heard: "", queued: "", timer: 0, muted: false, speaking: "", started: Date.now() };
  hearing.onresult = (event) => {
    let finals = "", interim = "";
    for (const result of event.results) (result.isFinal ? (finals += result[0].transcript) : (interim += result[0].transcript));
    const heard = `${finals}${interim}`.trim();
    if (!heard) return;
    // Over the bot's own voice, only new words count, so its echo doesn't cut it off.
    if (call.speaking) {
      const own = new Set(call.speaking.toLowerCase().match(/[a-z']+/g) || []);
      const fresh = (heard.toLowerCase().match(/[a-z']+/g) || []).filter((w) => !own.has(w));
      if (fresh.length < 2) return;
      speechSynthesis.cancel();
      call.speaking = "";
    }
    call.heard = heard;
    status("Listening", heard);
    $("#call-send").hidden = false;
    clearTimeout(call.timer);
    call.timer = setTimeout(endTurn, patience(heard));
  };
  hearing.onend = () => { if (call && !call.muted) try { hearing.start(); } catch {} };
  hearing.onerror = (event) => { if (event.error === "not-allowed") { alertLine("The browser didn't allow the microphone."); endCall(); } };
  hearing.start();
  $("#call").hidden = false;
  $("#log").classList.add("on-call");
  face($("#call-face"), byId(open));
  status("Listening", "Go ahead, I'm listening.");
  call.clock = setInterval(() => {
    const s = Math.floor((Date.now() - call.started) / 1000);
    $("#call-clock").textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }, 1000);
}
function endTurn() {
  if (!call?.heard) return;
  const text = call.heard;
  call.heard = "";
  $("#call-send").hidden = true;
  // The browser keeps every result of a session, so a fresh session starts the next turn clean.
  call.hearing.abort();
  // Said while the bot works: it goes in as soon as this job ends.
  if (busy.has(open)) {
    call.queued = `${call.queued} ${text}`.trim();
    return status("Working", "Got it, that's next.");
  }
  status("Working", "Talk to add to the job.");
  send(text, true);
}
function endCall() {
  if (!call) return;
  clearTimeout(call.timer);
  clearInterval(call.clock);
  const hearing = call.hearing;
  call = null;
  hearing.abort();
  speechSynthesis.cancel();
  $("#call").hidden = true;
  $("#log").classList.remove("on-call");
}
const local = (host) => ["localhost", "127.0.0.1"].includes(host);
const testing = () => { try { return local(location.hostname) && local(new URL(store.get("api", "")).hostname); } catch { return false; } };
const folderName = () => folder?.name || "your private folder";
const alertLine = (text) => noteLine(byId(open), text, false).classList.add("problem");

function libraryDialog() {
  const lib = $("#lib");
  lib.replaceChildren(...library.map((entry) => {
    const button = document.createElement("button");
    button.type = "button";
    const text = document.createElement("span");
    text.innerHTML = "<b></b><small></small>";
    text.firstChild.textContent = entry.name;
    text.lastChild.textContent = entry.blurb;
    button.append(newFace(entry), text);
    button.disabled = Boolean(byName(entry.name));
    button.onclick = () => {
      bots.push({ id: crypto.randomUUID(), name: entry.name, role: entry.role, blurb: entry.blurb, shape: entry.shape, color: entry.color });
      save();
      button.disabled = true;
      render();
    };
    return button;
  }));
  $("#library").showModal();
}

function settingsDialog() {
  $("#lead-model").value = settings.lead;
  $("#helper-model").value = settings.helper;
  const pick = $("#voice-pick");
  pick.replaceChildren(new Option("The best one this browser has", ""), ...speechSynthesis.getVoices().filter((v) => v.lang.startsWith((navigator.language || "en").slice(0, 2))).map((v) => new Option(v.name, v.name)));
  pick.value = settings.voice;
  $("#settings").showModal();
}

function startClient(key) {
  // numo.api points the app at a local stand-in for testing.
  client = new Anthropic({ apiKey: key, dangerouslyAllowBrowser: true, maxRetries: 2, baseURL: testing() ? store.get("api") : undefined });
}

async function boot() {
  drawings = (await Promise.all([...Array(12).keys()].map((n) => fetch(`../bots/${n}.svg`).then((r) => r.text())))).map((svg) => svg.replace(/<style>.*?<\/style>/s, ""));
  library = (await fetch("../library.json").then((r) => r.json())).bots;
  bots ??= [LEAD, ...STARTERS.map((name) => library.find((b) => b.name === name)).filter(Boolean).map((b) => ({ id: crypto.randomUUID(), ...b }))];
  document.querySelectorAll(".face[data-shape]").forEach((spot) => face(spot, LEAD));
  // A test opens the browser's private folder instead of picking one.
  if (testing() && location.hash === "#private-folder") folder = await navigator.storage.getDirectory();
  if (folder) $("#folder-name").textContent = folderName();
  render();

  const key = store.get("key", "");
  if (key) startClient(key);
  else $("#setup").showModal();
  $("#setup-form").addEventListener("submit", (event) => {
    const value = $("#key").value.trim();
    if (!value.startsWith("sk-ant-")) {
      event.preventDefault();
      $("#setup-problem").hidden = false;
      $("#setup-problem").textContent = "That doesn't look like an Anthropic key. They start with sk-ant-.";
      return;
    }
    store.set("key", value);
    startClient(value);
  });
  $("#setup").addEventListener("cancel", (event) => { if (!client) event.preventDefault(); });

  $("#composer").addEventListener("submit", (event) => {
    event.preventDefault();
    if (!client) return $("#setup").showModal();
    const text = $("#message").value.trim();
    if (!text) return;
    $("#message").value = "";
    $("#message").style.height = "";
    if (!busy.has(open)) return send(text);
    typed.set(open, `${typed.get(open) ?? ""}\n\n${text}`.trim());
    noteLine(byId(open), `Got it: "${text.length > 60 ? `${text.slice(0, 60)}…` : text}" goes in when this is done.`, false);
  });
  $("#message").addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.shiftKey && !event.isComposing) { event.preventDefault(); $("#composer").requestSubmit(); }
  });
  $("#message").addEventListener("input", (event) => { event.target.style.height = ""; event.target.style.height = `${event.target.scrollHeight}px`; });

  $("#folder").addEventListener("click", async () => {
    if (!window.showDirectoryPicker) return alertLine("Opening a folder needs Chrome or Edge on a computer. You can still chat and call.");
    try {
      folder = await showDirectoryPicker({ mode: "readwrite" });
      $("#folder-name").textContent = folderName();
      render();
    } catch {}
  });
  $("#add-bot").addEventListener("click", libraryDialog);
  $("#open-settings").addEventListener("click", settingsDialog);
  $("#settings").addEventListener("close", () => {
    settings = { lead: $("#lead-model").value, helper: $("#helper-model").value, voice: $("#voice-pick").value };
    store.set("settings", settings);
  });
  $("#forget").addEventListener("click", () => {
    for (const name of ["key", "chats", "bots", "settings", "api"]) localStorage.removeItem(`numo.${name}`);
    location.reload();
  });

  $("#start-call").disabled = !Hearing;
  $("#start-call").title = Hearing ? "Call" : "Calls need Chrome, Edge or Safari";
  $("#start-call").addEventListener("click", () => (client ? startCall() : $("#setup").showModal()));
  $("#call-end").addEventListener("click", endCall);
  $("#call-send").addEventListener("click", () => { clearTimeout(call?.timer); endTurn(); });
  $("#call-face").addEventListener("click", () => { speechSynthesis.cancel(); if (call) call.speaking = ""; });
  $("#call-mute").addEventListener("click", () => {
    if (!call) return;
    call.muted = !call.muted;
    $("#call-mute").setAttribute("aria-pressed", call.muted);
    if (call.muted) { call.hearing.abort(); status("Muted", "Unmute when you want to talk."); }
    else { call.hearing.start(); status("Listening", "Go ahead, I'm listening."); }
  });
}

boot().catch((error) => { document.body.prepend(Object.assign(document.createElement("p"), { className: "problem", textContent: `Numo couldn't start: ${error.message}` })); });
