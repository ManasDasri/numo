// Menus, the theme switch, and lanterns whose eyes follow the pointer. Every page loads this.
export {};
const root = document.documentElement;

// The desktop menus share one panel that morphs from one menu to the next.
const top = document.querySelector<HTMLElement>("[data-top]")!;
const mega = document.querySelector<HTMLElement>("[data-mega]")!;
const box = document.querySelector<HTMLElement>("[data-box]")!;
const buttons = [...document.querySelectorAll<HTMLButtonElement>("[data-menu]")];
const panes = buttons.map((button) => document.getElementById(button.getAttribute("aria-controls")!)!);
const links = (pane: HTMLElement) => [...pane.querySelectorAll<HTMLAnchorElement>("a")];
const mouse = (event: PointerEvent) => event.pointerType === "mouse";
let current = -1;
let opener = 0;
let closer = 0;
let hovered = 0;

function place(index: number) {
  const pane = panes[index]!;
  const width = pane.offsetWidth;
  const left = buttons[index]!.getBoundingClientRect().left - 14;
  box.style.setProperty("--w", `${width}px`);
  box.style.setProperty("--h", `${pane.offsetHeight}px`);
  box.style.setProperty("--x", `${Math.round(Math.max(16, Math.min(left, innerWidth - 16 - width)))}px`);
}
function show(index: number, focus?: "first" | "last") {
  clearTimeout(closer);
  const opening = current < 0;
  panes.forEach((pane, n) => {
    pane.toggleAttribute("data-active", n === index);
    pane.inert = n !== index;
    pane.dataset.side = n < index ? "before" : n > index ? "after" : "";
    buttons[n]!.setAttribute("aria-expanded", String(n === index));
  });
  box.classList.toggle("instant", opening);
  place(index);
  void box.offsetWidth;
  box.classList.remove("instant");
  mega.toggleAttribute("data-open", true);
  current = index;
  const list = links(panes[index]!);
  if (focus) (focus === "first" ? list[0] : list.at(-1))?.focus();
}
function hide(refocus = false) {
  clearTimeout(opener);
  if (current < 0) return;
  const button = buttons[current]!;
  mega.removeAttribute("data-open");
  for (const pane of panes) pane.inert = true;
  for (const each of buttons) each.setAttribute("aria-expanded", "false");
  current = -1;
  if (refocus) button.focus();
}

buttons.forEach((button, index) => {
  button.addEventListener("click", () => {
    // A click just after the pointer opened it keeps it open, rather than shutting it at once.
    if (current === index && Date.now() - hovered > 400) hide();
    else show(index);
  });
  button.addEventListener("pointerenter", (event) => {
    if (!mouse(event)) return;
    clearTimeout(closer);
    clearTimeout(opener);
    if (current >= 0) return show(index);
    opener = window.setTimeout(() => { show(index); hovered = Date.now(); }, 80);
  });
  button.addEventListener("pointerleave", () => clearTimeout(opener));
  button.addEventListener("keydown", (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (step) {
      event.preventDefault();
      const next = (index + step + buttons.length) % buttons.length;
      buttons[next]!.focus();
      if (current >= 0) show(next);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      show(index, event.key === "ArrowDown" ? "first" : "last");
    }
  });
});
top.addEventListener("pointerenter", () => clearTimeout(closer));
top.addEventListener("pointerleave", (event) => {
  if (mouse(event) && current >= 0) closer = window.setTimeout(() => hide(), 220);
});
mega.addEventListener("keydown", (event) => {
  if (current < 0) return;
  const list = links(panes[current]!);
  const at = list.indexOf(document.activeElement as HTMLAnchorElement);
  const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: list.length - 1 }[event.key];
  if (to === undefined) return;
  event.preventDefault();
  list[(to + list.length) % list.length]?.focus();
});
addEventListener("resize", () => { if (current >= 0) place(current); });

// The phone menu: a sheet under the bar.
const burger = document.querySelector<HTMLButtonElement>("[data-burger]")!;
const sheet = document.getElementById("mobile-menu")!;
function sheetOpen(open: boolean) {
  burger.setAttribute("aria-expanded", String(open));
  burger.setAttribute("aria-label", open ? "Close menu" : "Menu");
  sheet.hidden = !open;
  root.classList.toggle("menu-open", open);
}
burger.addEventListener("click", () => sheetOpen(sheet.hidden));
sheet.addEventListener("click", (event) => { if ((event.target as Element).closest("a")) sheetOpen(false); });
matchMedia("(min-width: 901px)").addEventListener("change", () => sheetOpen(false));

document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (current >= 0) hide(true);
  else if (!sheet.hidden) { sheetOpen(false); burger.focus(); }
});
document.addEventListener("click", (event) => { if (!top.contains(event.target as Node)) hide(); });
document.addEventListener("focusin", (event) => { if (!mega.contains(event.target as Node) && !buttons.includes(event.target as HTMLButtonElement)) hide(); });

const toggle = document.querySelector<HTMLButtonElement>("[data-theme-toggle]");
const label = () => toggle?.setAttribute("aria-label", `Switch to ${root.dataset.theme === "dark" ? "light" : "dark"} theme`);
label();
toggle?.addEventListener("click", () => {
  root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
  localStorage.setItem("numo-theme", root.dataset.theme);
  label();
});

const scrolled = () => root.classList.toggle("scrolled", scrollY > 4);
addEventListener("scroll", scrolled, { passive: true });
scrolled();

// Eyes look towards the pointer, a little, and rest when it leaves.
if (matchMedia("(pointer: fine)").matches && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
  let frame = 0;
  let pointer: PointerEvent | undefined;
  const look = () => {
    frame = 0;
    for (const face of document.querySelectorAll<HTMLElement>("[data-follow]")) {
      const box = face.getBoundingClientRect();
      if (!box.width || box.bottom < 0 || box.top > innerHeight || !pointer) continue;
      const x = pointer.clientX - box.x - box.width / 2;
      const y = pointer.clientY - box.y - box.height / 2;
      const reach = Math.max(Math.hypot(x, y), box.width * 2);
      face.querySelector("g")?.setAttribute("transform", `translate(${(18 * x) / reach} ${(17 * y) / reach})`);
    }
  };
  addEventListener("pointermove", (event) => {
    pointer = event;
    frame ||= requestAnimationFrame(look);
  }, { passive: true });
}
