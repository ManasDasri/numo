const $ = (selector) => document.querySelector(selector);
const COLORS = { Black: "", Blue: "#2E6BFF", Violet: "#7A4DFF", Pink: "#E14FBF", Red: "#F7504A", Orange: "#FF8126", Yellow: "#E9A100", Green: "#2BAF59", Teal: "#0FA8A0", Brown: "#9A6A4A" };
const SHAPES = ["Numo", "Circle", "Clover", "Pebble", "Drop", "Star", "Tall", "Dome", "Wide", "Peak", "Onion", "Cloud"];
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const BEHAVIOURS = {
  "Code fixer": [7, "Teal", "Find and fix bugs in this project, one at a time. Change as little as you can, and tell me how to check each fix."],
  Reviewer: [6, "Pink", "Review the code here like a careful teammate. Real bugs and security problems first. Skip matters of taste."],
  "Docs writer": [4, "Blue", "Keep the README and docs true to the code. Short, plain sentences."],
  Researcher: [2, "Violet", "Read papers and notes, then sum up what they agree and disagree on. Always quote the source."],
  Receipts: [8, "Orange", "Sort receipts by month, keep a table of totals, and point out anything missing."],
};

const bots = [];
const draw = (spot, drawing, color = spot.style.getPropertyValue("--c") || undefined) => {
  spot.innerHTML = drawing;
  // A bot is a lantern: shell, core, shine and eyes. Only the core takes the colour, and a black
  // or white bot's core glows white, as the shell is always dark.
  if (color !== undefined) spot.querySelectorAll("path")[1].setAttribute("fill", color || "#F2F2F2");
  spot.eyes = spot.querySelector("g");
};

let mouse;
function look() {
  for (const spot of bots) {
    const box = spot.getBoundingClientRect();
    if (!box.width || box.bottom < 0 || box.top > innerHeight) continue;
    const x = mouse.clientX - box.x - box.width / 2;
    const y = mouse.clientY - box.y - box.height / 2;
    const reach = Math.max(Math.hypot(x, y), box.width * 2);
    spot.eyes.setAttribute("transform", `translate(${(18 * x) / reach} ${(17 * y) / reach})`);
  }
  mouse = null;
}
addEventListener("pointermove", (event) => {
  if (!mouse) requestAnimationFrame(look);
  mouse = event;
});

const option = (row, name, pressed, inside, pick) => {
  const button = document.createElement("button");
  button.type = "button";
  button.title = name;
  button.setAttribute("aria-label", name);
  button.setAttribute("aria-pressed", pressed);
  button.append(inside);
  button.addEventListener("click", () => {
    for (const other of row.children) other.setAttribute("aria-pressed", other === button);
    pick();
  });
  row.append(button);
  return button;
};
const icon = (drawing, color) => {
  const spot = document.createElement("i");
  draw(spot, drawing, color);
  return spot;
};

function maker(drawings) {
  const made = { shape: 7, color: "Teal" };
  const show = () => {
    draw($("#made"), drawings[made.shape], COLORS[made.color]);
    for (const [number, button] of [...$("#shapes").children].entries()) {
      draw(button.firstChild, drawings[number + 1], COLORS[made.color]);
      button.setAttribute("aria-pressed", number + 1 === made.shape);
    }
    for (const button of $("#colors").children) button.setAttribute("aria-pressed", button.title === made.color);
  };
  const rename = () => ($("#made-name").textContent = $("#bot-name").value || "No name yet");
  SHAPES.slice(1).forEach((name, number) =>
    option($("#shapes"), name, false, icon(drawings[number + 1], ""), () => { made.shape = number + 1; show(); }));
  for (const [name, color] of Object.entries(COLORS)) {
    const dot = document.createElement("i");
    dot.style.background = color || "var(--ink)";
    option($("#colors"), name, false, dot, () => { made.color = name; show(); });
  }
  for (const [name, [shape, color, role]] of Object.entries(BEHAVIOURS)) {
    const pick = () => {
      Object.assign(made, { shape, color });
      $("#bot-name").value = name;
      $("#role").textContent = role;
      rename();
      show();
    };
    option($("#behaviours"), name, name === "Code fixer", name, pick);
  }
  $("#role").textContent = BEHAVIOURS["Code fixer"][2];
  $("#bot-name").addEventListener("input", rename);
  show();
  // A bot from the library, loaded into the maker.
  makeBot = ({ name, shape, color, role }) => {
    for (const button of $("#behaviours").children) button.setAttribute("aria-pressed", false);
    Object.assign(made, { shape, color: Object.keys(COLORS)[color] });
    $("#bot-name").value = name;
    $("#role").textContent = role;
    rename();
    show();
  };
}
let makeBot;

// The library: the app's ready-made bots, by kind, with a search.
function library(drawings, { kinds, bots: all }) {
  const state = { kind: "All", find: "" };
  const shelf = $("#shelf");
  const cards = all.map((bot) => {
    const card = document.createElement("li");
    const open = document.createElement("button");
    open.type = "button";
    open.className = "lib-card";
    open.setAttribute("aria-expanded", false);
    const face = icon(drawings[bot.shape], Object.values(COLORS)[bot.color]);
    const text = document.createElement("span");
    text.innerHTML = `<b></b><small></small>`;
    text.querySelector("b").textContent = bot.name;
    text.querySelector("small").textContent = bot.blurb;
    const kind = document.createElement("em");
    kind.textContent = bot.kind;
    open.append(face, text, kind);
    const more = document.createElement("div");
    more.className = "lib-more";
    more.hidden = true;
    const role = document.createElement("p");
    role.textContent = bot.role;
    const use = document.createElement("a");
    use.className = "pill dark";
    use.href = "#make";
    use.textContent = "Make this bot";
    use.addEventListener("click", () => makeBot?.(bot));
    more.append(role, use);
    open.addEventListener("click", () => {
      const opening = more.hidden;
      for (const other of cards) {
        other.more.hidden = true;
        other.open.setAttribute("aria-expanded", false);
        other.card.classList.remove("open");
      }
      more.hidden = !opening;
      open.setAttribute("aria-expanded", opening);
      card.classList.toggle("open", opening);
    });
    card.append(open, more);
    bots.push(face);
    return { card, open, more, bot, words: `${bot.name} ${bot.blurb} ${bot.kind} ${bot.role}`.toLowerCase() };
  });
  const show = () => {
    const find = state.find.trim().toLowerCase();
    const shown = cards.filter(({ bot, words }) => (state.kind === "All" || bot.kind === state.kind) && words.includes(find));
    shelf.replaceChildren(...shown.map(({ card }) => card));
    $("#shelf-empty").hidden = shown.length > 0;
    for (const button of $("#lib-kinds").children) button.setAttribute("aria-pressed", button.textContent === state.kind);
  };
  for (const kind of ["All", ...kinds]) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = kind;
    button.addEventListener("click", () => { state.kind = kind; show(); });
    $("#lib-kinds").append(button);
  }
  $("#lib-find").addEventListener("input", (event) => { state.find = event.target.value; show(); });
  // The Bots menu picks a kind on the way down.
  for (const link of document.querySelectorAll("[data-kind]")) link.addEventListener("click", () => { state.kind = link.dataset.kind; show(); });
  show();
}

// The header's menus: open on hover or click, close with Escape, a click elsewhere or leaving.
function menus() {
  const header = $("#header");
  const buttons = [...document.querySelectorAll(".m-open")];
  let timer;
  const set = (button) => {
    for (const other of buttons) {
      const on = other === button;
      other.setAttribute("aria-expanded", on);
      document.getElementById(other.getAttribute("aria-controls")).classList.toggle("open", on);
    }
    header.classList.toggle("menu-open", !!button);
  };
  const close = () => { set(null); setBurger(false); };
  const setBurger = (on) => {
    $("#burger").setAttribute("aria-expanded", on);
    $("#mega").classList.toggle("all", on);
    header.classList.toggle("sheet", on);
  };
  const fine = matchMedia("(hover: hover) and (pointer: fine)");
  for (const button of buttons) {
    button.addEventListener("click", () => set(button.getAttribute("aria-expanded") === "true" ? null : button));
    button.addEventListener("pointerenter", () => {
      if (!fine.matches) return;
      clearTimeout(timer);
      timer = setTimeout(() => set(button), header.classList.contains("menu-open") ? 0 : 90);
    });
  }
  header.addEventListener("pointerleave", () => { clearTimeout(timer); if (fine.matches) timer = setTimeout(() => set(null), 220); });
  header.addEventListener("pointerenter", () => clearTimeout(timer));
  $("#burger").addEventListener("click", () => { set(null); setBurger($("#burger").getAttribute("aria-expanded") !== "true"); });
  addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !header.matches(".menu-open, .sheet")) return;
    const open = buttons.find((button) => button.getAttribute("aria-expanded") === "true");
    close();
    (open || $("#burger")).focus();
  });
  addEventListener("pointerdown", (event) => { if (!header.contains(event.target)) close(); });
  header.addEventListener("focusout", (event) => { if (event.relatedTarget && !header.contains(event.relatedTarget)) close(); });
  for (const link of $("#mega").querySelectorAll("a")) link.addEventListener("click", close);
}

const JOBS = {
  "Fix a bug": {
    who: "Code fixer",
    ask: "The cart total comes out as NaN. Find out why and fix it.",
    look: "Searched for total",
    plan: ["Find where the total is added up", "Work out what goes wrong", "Fix it and say how to check"],
    quotes: 2,
    card: "Stop the cart loop from reading past the last item",
    changes: [["src/total.js", "+1 −1", ["− for (let i = 0; i <= items.length; i++) {", "+ for (let i = 0; i < items.length; i++) {"]]],
    done: "Fixed. The loop ran one step too far, so it added an item that isn't there. To check it, run node src/index.js: it should print 450.",
  },
  "Sort my receipts": {
    who: "Receipts",
    ask: "Sort these receipts by month and tell me what's missing.",
    look: "Read 4 files",
    plan: ["Read every receipt", "Group them by month", "Add a table of totals"],
    quotes: 4,
    card: "Sort 3 receipts by month and add a table of totals",
    changes: [
      ["scan(3).pdf", "to October/harbour-inn.pdf"],
      ["IMG_2207.jpg", "to October/studio-north.jpg"],
      ["receipt-final.pdf", "to November/acme-print.pdf"],
      ["totals.csv", "is a new file, 4 lines"],
    ],
    done: "Sorted into October and November. One receipt, no-total.txt, has its total torn off, so I left it where it was. Ask the shop for a copy.",
  },
  "Compare papers": {
    who: "Researcher",
    ask: "What do these two sleep studies disagree on?",
    look: "Read 2 files",
    plan: ["Read both papers", "Compare what they found", "Quote the parts that differ"],
    quotes: 3,
    done: "They disagree on naps. The first says they “made no difference”. The second found people were “quicker after a short nap”. The second only tested 24 people, so I'd trust it less.",
  },
};

const make = (tag, name, ...inside) => {
  const made = document.createElement(tag);
  if (name) made.className = name;
  made.append(...inside);
  return made;
};

function play(drawings) {
  const [log, status, plan, people] = ["#log", "#status", "#plan", "#app-team"].map($);
  const looks = { Numo: [0, ""] };
  for (const name of ["Code fixer", "Receipts", "Researcher"]) looks[name] = [BEHAVIOURS[name][0], COLORS[BEHAVIOURS[name][1]]];
  const bot = (name) => icon(drawings[looks[name][0]], looks[name][1]);
  const rows = {};
  for (const name of Object.keys(looks)) {
    const said = make("small", "", "");
    rows[name] = make("div", "", bot(name), make("span", "", make("b", "", name), said));
    rows[name].said = said;
    people.append(rows[name]);
  }

  let run = 0;
  const caption = (text) => ($("#caption").textContent = text);
  const add = (item) => {
    log.append(item);
    log.scrollTop = log.scrollHeight;
    return item;
  };
  const working = (text, names = []) => {
    const hop = make("i", "hop");
    let shape = 1;
    const shift = () => draw(hop, drawings[(shape = (shape % 8) + 1)], "");
    shift();
    if (!calm) hop.addEventListener("animationiteration", shift);
    status.replaceChildren(...(text ? [hop, text] : []));
    for (const name in rows) {
      rows[name].firstChild.classList.toggle("hop", names.includes(name));
      rows[name].said.textContent = names.includes(name) ? "Working on it" : name === "Numo" ? "Main bot" : "Ready";
    }
  };

  const start = async (name) => {
    const job = JOBS[name];
    const mine = ++run;
    // Anything still waiting stops here once another job starts.
    const wait = (time) => new Promise((go) => setTimeout(() => mine === run && go(), time));
    const tick = (done) => [...plan.querySelectorAll("li")].forEach((step, number) => (step.className = number < done ? "done" : number === done ? "doing" : ""));
    const answer = (...choices) => new Promise((go) => {
      const buttons = make("div", "actions", ...choices.map((choice, number) => {
        const button = make("button", number ? "pill" : "pill dark", choice);
        button.type = "button";
        button.addEventListener("click", () => {
          buttons.remove();
          if (mine === run) go(number);
        });
        return button;
      }));
      log.lastElementChild.append(buttons);
      log.scrollTop = log.scrollHeight;
    });

    log.replaceChildren();
    plan.replaceChildren();
    add(make("p", "you", job.ask));
    working("Working on it", ["Numo"]);
    caption("You ask the main bot, in plain words.");
    await wait(1700);
    plan.replaceChildren(make("b", "", "Plan"), make("ol", "", ...job.plan.map((step) => make("li", "", step))));
    tick(0);
    caption("It writes a plan you can follow.");
    await wait(1900);
    const state = make("small", "", "Reading");
    add(make("div", "bubble helper", bot(job.who), make("span", "", make("b", "", job.who), state)));
    working("Working on it", ["Numo", job.who]);
    caption(`It brings in ${job.who}, who sees only the folder you picked.`);
    await wait(1500);
    log.insertBefore(make("p", "note", job.look), log.lastElementChild);
    tick(1);
    await wait(1500);
    state.textContent = `Done, ${job.quotes} quotes checked`;
    tick(2);
    working("Working on it", ["Numo"]);
    caption("Numo looks up every quote in your files before trusting it.");
    await wait(2000);

    if (job.card) {
      const changes = job.changes.map(([file, how, lines]) => {
        const row = make("div", "change", make("b", "", file), " ", make("small", "", how));
        if (lines) row.append(make("pre", "", ...lines.map((line, number) => make("span", number ? "new" : "old", line))));
        return row;
      });
      const card = add(make("div", "bubble card-change", make("strong", "", job.card), ...changes));
      const many = `${job.changes.length} change${job.changes.length > 1 ? "s" : ""}`;
      working("");
      status.textContent = "Waiting for you";
      caption("Nothing has changed yet. You decide.");
      if (await answer(`Make ${many}`, "Don't")) {
        card.append(make("small", "", "You said no. Nothing was changed."));
        caption("No means no. Your files weren't touched.");
        working("");
        return;
      }
      working("Working on it", ["Numo"]);
      await wait(1300);
      tick(3);
      add(make("p", "bubble", job.done));
      working("");
      caption("Changed your mind? Undo puts it all back.");
      add(make("div", "undo"));
      await answer(`Undo ${many}`);
      log.lastElementChild.append("Put back as it was.");
      caption("Everything is back as it was.");
      return;
    }
    tick(3);
    add(make("p", "bubble", job.done));
    working("");
    caption("Some jobs only need an answer, so no file was changed.");
  };

  for (const name in JOBS) option($("#jobs"), name, false, name, () => start(name));
  working("");
  new IntersectionObserver(([seen], watcher) => {
    if (!seen.isIntersecting) return;
    watcher.disconnect();
    if (!run) $("#jobs button").click();
  }, { threshold: 0.5 }).observe($(".app"));
}

// Each part starts on its own, so one failing never stops the rest.
const safely = (part) => { try { part(); } catch (error) { console.error(error); } };

safely(() => $("#theme").addEventListener("click", () => {
  const dark = matchMedia("(prefers-color-scheme: dark)").matches;
  const now = document.documentElement.style.colorScheme || (dark ? "dark" : "light");
  const next = now === "dark" ? "light" : "dark";
  document.documentElement.style.colorScheme = next;
  try { localStorage.theme = next; } catch {}
}));

let drawings = [];
const WORDS = [["code", 7], ["receipts", 8], ["research", 2], ["docs", 4], ["reviews", 6], ["files", 3]];
function words() {
  if (calm) return;
  const pill = $(".word");
  let at = 0;
  const roll = $(".roll");
  setInterval(() => {
    if (document.hidden) return;
    at = (at + 1) % WORDS.length;
    // The old word rolls out as the new one rolls in, so the pill is never empty.
    const old = $("#word");
    const next = old.cloneNode();
    next.textContent = WORDS[at][0];
    roll.style.width = `${old.offsetWidth}px`;
    old.removeAttribute("id");
    old.className = "out";
    next.className = "in";
    roll.append(next);
    requestAnimationFrame(() => (roll.style.width = `${next.offsetWidth}px`));
    setTimeout(() => old.remove(), 500);
    pill.classList.remove("turn");
    void pill.offsetWidth;
    pill.classList.add("turn");
    if (drawings.length) draw($("#word-bot"), drawings[WORDS[at][1]]);
  }, 2600);
}

// [phase, status, caption, wait, line for the chat: "you", "bot" or "step"]
const CALL = [
  ["listen", "Listening", "Go ahead.", 1800],
  ["listen", "Listening", "Find every invoice over $500 from March, and check them against the bank.", 3000, "you"],
  ["busy", "Receipts is reading 12 files", "Step 1 of 3. Talk to add to the job.", 2400, "step"],
  ["speak", "Speaking", "On it. Receipts has the invoices, and Bank is pulling March.", 2800, "bot"],
  ["busy", "Bank is matching 4 payments", "Step 2 of 3.", 2400, "step"],
  ["speak", "Speaking", "Four invoices, all paid. The biggest is Northwind, at $1,240, and", 2200, "bot"],
  ["listen", "Listening", "Just the total, please.", 2000, "you"],
  ["speak", "Speaking", "$3,870, across four invoices.", 3600, "bot"],
];
function call() {
  const phone = $("#phone"), status = $("#call-status"), caption = $("#call-caption"), clock = $("#clock"), log = $("#call-log");
  let step = 0, seconds = 0, live = false, muted = false, ended = false, next, started = false;
  const say = () => {
    const [phase, words, line, wait, who] = CALL[step];
    if (step === 0) log.replaceChildren();
    phone.classList.toggle("busy", phase !== "listen");
    status.textContent = words;
    caption.textContent = line;
    if (who) {
      const said = document.createElement("p");
      said.className = who;
      said.textContent = who === "step" ? words : line;
      log.append(said);
      while (log.children.length > 5) log.firstChild.remove();
    }
    step = (step + 1) % CALL.length;
    next = setTimeout(say, wait);
  };
  setInterval(() => {
    if (!live || ended || document.hidden) return;
    seconds++;
    clock.textContent = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  }, 1000);
  const pause = () => { clearTimeout(next); phone.classList.remove("busy"); };
  $("#mute").addEventListener("click", () => {
    if (ended) return;
    muted = !muted;
    $("#mute").setAttribute("aria-pressed", muted);
    $("#mute").setAttribute("aria-label", muted ? "Unmute" : "Mute");
    phone.classList.toggle("quiet", muted);
    if (muted) {
      pause();
      [status.textContent, caption.textContent] = ["Muted", "Unmute when you want to talk."];
    } else say();
  });
  $("#hang-up").addEventListener("click", () => {
    ended = !ended;
    $("#hang-up").setAttribute("aria-label", ended ? "Call again" : "End call");
    phone.classList.toggle("quiet", ended || muted);
    $("#hang-up").classList.toggle("again", ended);
    if (ended) {
      pause();
      [status.textContent, caption.textContent] = ["Call ended", "Press the green button to call again."];
    } else {
      [step, seconds, muted] = [0, 0, false];
      $("#mute").setAttribute("aria-pressed", false);
      phone.classList.remove("quiet");
      say();
    }
  });
  new IntersectionObserver(([seen]) => {
    live = seen.isIntersecting;
    if (live && !started) say((started = true));
  }, { threshold: 0.3 }).observe(phone);
}


safely(words);
safely(call);
safely(menus);
// Dodo Payments product for sponsoring, from the Dodo dashboard. Until it's set, sponsoring goes through GitHub Sponsors.
const DODO_PRODUCT = "";
safely(() => {
  const name = $("#sponsor-name");
  const checkout = () => {
    const back = `${location.origin}${location.pathname}?sponsored=1#sponsors`;
    const query = new URLSearchParams({ quantity: "1", redirect_url: back });
    if (name.value.trim()) query.set("metadata_company", name.value.trim());
    return `https://checkout.dodopayments.com/buy/${DODO_PRODUCT}?${query}`;
  };
  if (DODO_PRODUCT) for (const link of document.querySelectorAll("[data-sponsor]")) link.addEventListener("click", () => (link.href = checkout()));
  const params = new URLSearchParams(location.search);
  if (params.get("sponsored") && params.get("status") === "succeeded") $("#thanks").hidden = false;
  const logo = $("#sponsored-img");
  name.addEventListener("input", () => {
    const text = name.value.trim();
    for (const sign of document.querySelectorAll(".sign > span")) {
      sign.dataset.empty ??= sign.textContent;
      sign.textContent = text || sign.dataset.empty;
    }
    $("#sponsored-name").textContent = text || "your logo?";
    $("#sponsored-name").hidden = !text && !logo.hidden;
  });
  // A logo tried here is shown from this browser only, never uploaded.
  $("#sponsor-logo").addEventListener("change", (event) => {
    const file = event.target.files[0];
    if (!file || !file.type.startsWith("image/")) return;
    const url = URL.createObjectURL(file);
    for (const img of [...document.querySelectorAll(".sign img"), logo]) Object.assign(img, { src: url, hidden: false });
    for (const sign of document.querySelectorAll(".sign > span")) sign.hidden = true;
    $("#sponsored-name").hidden = !name.value.trim();
  });
});
safely(() => $("#copy").addEventListener("click", async () => {
  await navigator.clipboard.writeText($(".terminal code").textContent);
  $("#copy").textContent = "Copied";
  setTimeout(() => ($("#copy").textContent = "Copy"), 1600);
}));

Promise.all(SHAPES.map((_, number) => fetch(`bots/${number}.svg`).then((file) => file.text()))).then((files) => {
  drawings = files.map((file) => file.replace(/<style>.*?<\/style>/, ""));
  for (const spot of document.querySelectorAll("[data-bot]")) {
    safely(() => draw(spot, drawings[spot.firstElementChild.getAttribute("src").match(/\d/)[0]]));
    bots.push(spot);
  }
  safely(() => maker(drawings));
  safely(() => play(drawings));
  fetch("library.json").then((file) => file.json()).then((list) => safely(() => library(drawings, list)));
});
