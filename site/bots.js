const $ = (selector) => document.querySelector(selector);
const all = (selector) => [...document.querySelectorAll(selector)];
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
// Each part starts on its own, so one failing never stops the rest.
const safely = (part) => { try { part(); } catch (error) { console.error(error); } };
const bot = (n, c = "") => `<i data-bot${c ? ` style="--c:${c}"` : ""}><img src="bots/${n}.svg" alt=""></i>`;

let drawings = [];
const bots = [];
const draw = (spot, drawing) => {
  const color = spot.style.getPropertyValue("--c");
  spot.innerHTML = drawing;
  const body = spot.querySelector("path");
  body.setAttribute("class", color ? "" : "numo");
  body.setAttribute("fill", color);
  spot.eyes = spot.querySelector("g");
  bots.push(spot);
};
const drawAll = (root = document) => {
  if (!drawings.length) return;
  for (const spot of root.querySelectorAll("[data-bot]:not(:has(svg))")) {
    const number = spot.firstElementChild?.getAttribute("src")?.match(/\d/)?.[0];
    if (number) draw(spot, drawings[number]);
  }
};

// Every bot on the page keeps an eye on the pointer.
let mouse;
function look() {
  for (const spot of bots) {
    const box = spot.getBoundingClientRect();
    if (!box.width || box.bottom < 0 || box.top > innerHeight || !spot.eyes) continue;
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

// The call: it starts when you answer or scroll on, and the bar shows who's talking.
let started = 0;
const clock = () => {
  const seconds = started ? Math.floor((Date.now() - started) / 1000) : 0;
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
};
const answer = () => {
  if (started) return;
  started = Date.now();
  document.body.classList.add("answered");
  setInterval(() => ($("#bar-clock").textContent = clock()), 1000);
};
safely(() => {
  $("#answer").addEventListener("click", answer);
  new IntersectionObserver(([entry]) => {
    if (!entry.isIntersecting && entry.boundingClientRect.top < 0) answer();
  }).observe($(".incoming"));
  new IntersectionObserver(([entry]) => {
    document.body.classList.toggle("answered", !!started && !entry.isIntersecting);
    if (entry.isIntersecting && started) $("#ended-clock").textContent = clock();
  }, { rootMargin: "0px 0px -40% 0px" }).observe($(".after"));
  const speaking = new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const turn = entry.target;
      $("#bar-name").textContent = turn.dataset.who;
      $("#bar").style.setProperty("--c", turn.dataset.c || "#fff");
      const face = $("#bar-face");
      face.innerHTML = bot(turn.dataset.bot, turn.dataset.c);
      drawAll(face);
    }
  }, { rootMargin: "-45% 0px -45% 0px" });
  for (const turn of all(".turn")) speaking.observe(turn);
});

// Captions light up word by word as each bot's turn scrolls past.
safely(() => {
  if (calm) return;
  document.body.classList.add("live");
  const lines = all(".say").map((say) => {
    say.innerHTML = say.textContent.split(" ").map((word) => `<span class="w">${word.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</span>`).join(" ");
    return [say, [...say.children]];
  });
  const joins = all(".joins li");
  const read = () => {
    for (const [say, words] of lines) {
      const box = say.getBoundingClientRect();
      const done = Math.min(1, Math.max(0, (innerHeight * 0.82 - box.top) / (box.height + innerHeight * 0.3)));
      words.forEach((word, at) => word.classList.toggle("on", at < Math.ceil(done * words.length)));
    }
    for (const join of joins) join.classList.toggle("on", join.getBoundingClientRect().top < innerHeight * 0.85);
  };
  let waiting = false;
  addEventListener("scroll", () => {
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => { read(); waiting = false; });
  }, { passive: true });
  read();
});

// Receipts asks, and nothing changes until you click.
safely(() => {
  const ask = $("#ask"), done = $("#ask-done");
  const settle = (text, undo) => {
    ask.classList.add("settled");
    done.hidden = false;
    done.innerHTML = `<span>${text}</span>`;
    if (undo) {
      const back = Object.assign(document.createElement("button"), { type: "button", textContent: "Undo 3 changes" });
      back.addEventListener("click", () => settle("Undone. They're back as they were.", false));
      done.append(back);
    }
  };
  $("#ask-yes").addEventListener("click", () => settle("Renamed 3 receipts.", true));
  $("#ask-no").addEventListener("click", () => settle("Okay. Nothing changed.", false));
});

// A made-up job that plays out in the call. Any change still waits for a click.
const NUMO = [0, ""], FIXER = [7, "#0FA8A0"], RECEIPTS = [8, "#FF8126"], RESEARCHER = [2, "#7A4DFF"];
const JOBS = [
  ["The cart total comes out as NaN. Find out why and fix it.", FIXER, "Code fixer", [
    ["Reading 14 files"], ["Found it: cart.js, line 42 reads a price as text"],
    ["ask", "Change 1 line in cart.js?", "Make 1 change"],
    ["answer", "Fixed. Prices are read as numbers now, and the cart totals $48.50 again. Undo is one click away."]]],
  ["Sort this month's receipts and add up the totals.", RECEIPTS, "Receipts", [
    ["Reading 9 files"], ["Found 9 receipts, and 1 has no total"],
    ["ask", "Move 9 files into March and write totals.csv?", "Make 10 changes"],
    ["answer", "Done. March comes to $2,310. studio.pdf has no total, so I left it out and flagged it."]]],
  ["What do these three papers agree on?", RESEARCHER, "Researcher", [
    ["Reading 3 papers"], ["Checking 6 quotes against the files"],
    ["answer", "All three find that sleep helps memory. They split on naps: two say they help, one found no effect. Each point comes with its quote."]]],
];
safely(() => {
  const log = $("#log");
  let run = 0;
  const wait = (ms) => new Promise((go) => setTimeout(go, calm ? 0 : ms));
  const say = (html, kind) => {
    const line = Object.assign(document.createElement("li"), { className: kind, innerHTML: html });
    log.append(line);
    drawAll(line);
    return line;
  };
  async function play(number) {
    const mine = ++run;
    log.innerHTML = "";
    const [asked, helper, name, steps] = JOBS[number];
    say(`<span>${asked}</span>`, "you");
    await wait(700);
    if (mine !== run) return;
    say(`${bot(...NUMO)}<span><b>Numo</b> On it. I'll bring in ${name}.</span>`, "step");
    for (const [kind, text, yes] of steps) {
      await wait(1100);
      if (mine !== run) return;
      if (kind === "ask") {
        const card = say(`<div class="card"><p>${text}</p><div class="ask-buttons"><button type="button" class="strong">${yes}</button></div></div>`, "step");
        await new Promise((go) => card.querySelector("button").addEventListener("click", go, { once: true }));
        if (mine !== run) return;
        card.querySelector(".ask-buttons").textContent = "You said yes.";
      } else if (kind === "answer") {
        say(`${bot(...helper)}<span>${text}</span>`, "answer-line");
      } else {
        say(`${bot(...helper)}<span><b>${name}</b> ${kind}</span>`, "step");
      }
    }
  }
  for (const button of all(".jobs button")) {
    button.addEventListener("click", () => {
      for (const other of all(".jobs button")) other.setAttribute("aria-pressed", other === button);
      play(+button.dataset.job);
    });
  }
});

// Dodo Payments product for sponsoring, from the Dodo dashboard. Until it's set, sponsoring goes through GitHub Sponsors.
const DODO_PRODUCT = "";
safely(() => {
  const name = $("#sponsor-name");
  const checkout = () => {
    const back = `${location.origin}${location.pathname}?sponsored=1#hold`;
    const query = new URLSearchParams({ quantity: "1", redirect_url: back });
    if (name.value.trim()) query.set("metadata_company", name.value.trim());
    return `https://checkout.dodopayments.com/buy/${DODO_PRODUCT}?${query}`;
  };
  if (DODO_PRODUCT) for (const link of all("[data-sponsor]")) link.addEventListener("click", () => (link.href = checkout()));
  const params = new URLSearchParams(location.search);
  if (params.get("sponsored") && params.get("status") === "succeeded") $("#thanks").hidden = false;
  name.addEventListener("input", () => {
    const text = name.value.trim();
    for (const sign of all(".slot.open .sign")) sign.textContent = text || "Your name here";
    $("#brought-name").textContent = text || "your logo?";
    $("#brought-name").hidden = !text && !$("#brought-img").hidden;
  });
  // A logo tried here is shown from this browser only, never uploaded.
  $("#sponsor-logo").addEventListener("change", (event) => {
    const file = event.target.files[0];
    if (!file || !file.type.startsWith("image/")) return;
    const url = URL.createObjectURL(file);
    for (const img of [...all(".slot.open .logo-box img"), $("#brought-img")]) Object.assign(img, { src: url, hidden: false });
    $("#brought-name").hidden = !name.value.trim();
  });
});
safely(() => $("#copy").addEventListener("click", async () => {
  await navigator.clipboard.writeText($(".terminal code").textContent);
  $("#copy").textContent = "Copied";
  setTimeout(() => ($("#copy").textContent = "Copy"), 1600);
}));
safely(() => $("#theme").addEventListener("click", () => {
  const dark = matchMedia("(prefers-color-scheme: dark)").matches;
  const now = document.documentElement.style.colorScheme || (dark ? "dark" : "light");
  const next = now === "dark" ? "light" : "dark";
  document.documentElement.style.colorScheme = next;
  try { localStorage.theme = next; } catch {}
}));

Promise.all(Array.from({ length: 9 }, (_, number) => fetch(`bots/${number}.svg`).then((file) => file.text()))).then((files) => {
  drawings = files.map((file) => file.replace(/<style>.*?<\/style>/, ""));
  drawAll();
});
