// Menus, the theme switch, and lanterns whose eyes follow the pointer. Every page loads this.
const root = document.documentElement;

const menus = [...document.querySelectorAll<HTMLButtonElement>("[data-menu], [data-burger]")];
const panel = (button: HTMLButtonElement) => document.getElementById(button.getAttribute("aria-controls")!)!;
function close(except?: HTMLButtonElement) {
  for (const button of menus) {
    if (button === except) continue;
    button.setAttribute("aria-expanded", "false");
    panel(button).hidden = true;
  }
}
for (const button of menus) {
  button.addEventListener("click", () => {
    const open = button.getAttribute("aria-expanded") !== "true";
    close(button);
    button.setAttribute("aria-expanded", String(open));
    panel(button).hidden = !open;
  });
}
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  const open = menus.find((button) => button.getAttribute("aria-expanded") === "true");
  if (!open) return;
  close();
  open.focus();
});
document.addEventListener("click", (event) => {
  if (!(event.target as Element).closest(".menus > li, [data-burger], #mobile-menu")) close();
});
document.addEventListener("focusin", (event) => {
  if (!(event.target as Element).closest(".menus > li, .bar .ends, #mobile-menu")) close();
});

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
