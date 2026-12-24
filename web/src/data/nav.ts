import { bots, KINDS } from "./bots";

// A row shows a small drawn icon, or a lantern when `face` is set.
export type Link = { href: string; label: string; note?: string; icon?: keyof typeof ICONS; face?: [number, number] };
export type Column = { label: string; links: Link[]; more?: Link };
export type Card = { kind: "call" | "maker" | "build"; href: string; label: string; note: string };
export type Group = { label: string; links: Link[]; columns: Column[]; card: Card };

export const REPO = "https://github.com/ManasDasri/numo";
export const SPONSOR = "https://github.com/sponsors/ManasDasri";

// 24 by 24 line drawings, stroked in the text colour.
export const ICONS = {
  call: "M6.6 3.8h2.8l1.4 3.7-1.9 1.2a10 10 0 0 0 4.4 4.4l1.2-1.9 3.7 1.4v2.8a2 2 0 0 1-2.1 2A14.3 14.3 0 0 1 4.6 5.9a2 2 0 0 1 2-2.1Z M15 4.5a5 5 0 0 1 4.5 4.5",
  memory: "M7 4h10v16l-5-3.6L7 20Z M10 8.5h4",
  folder: "M3.5 7.5a2 2 0 0 1 2-2h3.8l2 2h7.2a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2Z M9.2 13.4l1.9 1.9 3.8-3.8",
  chip: "M9 9h6v6H9Z M6.5 5h11A1.5 1.5 0 0 1 19 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 17.5v-11A1.5 1.5 0 0 1 6.5 5Z M9.5 2.5V5M14.5 2.5V5M9.5 19v2.5M14.5 19v2.5M2.5 9.5H5M2.5 14.5H5M19 9.5h2.5M19 14.5h2.5",
  prompt: "M4.5 5h15a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1h-15a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z M7.5 10l2.5 2-2.5 2 M12.5 14.5h4",
  braces: "M9 4.5c-2 0-2.5 1-2.5 2.5v2.5c0 1.2-.8 2.5-2 2.5 1.2 0 2 1.3 2 2.5V17c0 1.5.5 2.5 2.5 2.5 M15 4.5c2 0 2.5 1 2.5 2.5v2.5c0 1.2.8 2.5 2 2.5-1.2 0-2 1.3-2 2.5V17c0 1.5-.5 2.5-2.5 2.5",
  dial: "M5 7h8M17 7h2M5 17h2M11 17h8M15 5v4M9 15v4",
  download: "M12 4v11 M7.5 10.5 12 15l4.5-4.5 M5 19.5h14",
  shield: "M12 3.5 19 6v5.6c0 4.1-3 7.3-7 8.9-4-1.6-7-4.8-7-8.9V6Z M9.2 12.1l2 2 3.8-3.8",
  code: "M8.5 7 3.5 12l5 5 M15.5 7l5 5-5 5 M13.4 5l-2.8 14",
  heart: "M12 19.5s-7.5-4.5-7.5-10A4.2 4.2 0 0 1 12 7.2a4.2 4.2 0 0 1 7.5 2.3c0 5.5-7.5 10-7.5 10Z",
  grid: "M5 5h5v5H5Z M14 5h5v5h-5Z M5 14h5v5H5Z M14 14h5v5h-5Z",
} as const;

const named = (name: string) => bots.find((bot) => bot.name === name)!;
const botLink = (name: string): Link => {
  const bot = named(name);
  return { href: `/directory/${bot.slug}/`, label: bot.name, note: bot.blurb, face: [bot.shape, bot.color] };
};
// Each kind shows its first bot's lantern, and names the bots in it.
const kinds: Link[] = KINDS.map((kind) => {
  const members = bots.filter((bot) => bot.kind === kind);
  const first = members[0]!;
  return { href: `/directory/?kind=${kind}`, label: kind, note: `${members.slice(0, 2).map((bot) => bot.name).join(", ")} +${members.length - 2}`, face: [first.shape, first.color] };
});

// The menus, and the footer's columns (`links`). Only pages that exist are listed.
const product: Link[] = [
  { href: "/product/calls/", label: "Calls", note: "Talk, cut in, carry on", icon: "call" },
  { href: "/product/team/", label: "One assistant, a team", note: "Specialists work behind Numo", face: [0, 0] },
  { href: "/product/memory/", label: "Memory", note: "Kept, shown, and yours to change", icon: "memory" },
  { href: "/product/permissions/", label: "Permissions", note: "One folder, and it asks first", icon: "folder" },
  { href: "/product/local/", label: "Native and local", note: "Rust, and what leaves your Mac", icon: "chip" },
];
const resources: Link[] = [
  { href: "/download/", label: "Get Numo", note: "Build it for your Mac", icon: "download" },
  { href: `${REPO}/blob/main/SECURITY.md`, label: "Security and privacy", note: "What leaves your Mac", icon: "shield" },
  { href: REPO, label: "Source code", note: "Apache-2.0 on GitHub", icon: "code" },
  { href: SPONSOR, label: "Sponsor", note: "From $7 a month", icon: "heart" },
];

export const GROUPS: Group[] = [
  {
    label: "Product",
    links: product,
    columns: [
      { label: "Product", links: product },
      {
        label: "Thinks with",
        links: [
          { href: "/#models", label: "Claude", note: "Through Claude Code, on your plan", icon: "prompt" },
          { href: "/#models", label: "ChatGPT", note: "Through Codex, with your sign-in", icon: "braces" },
          { href: "/#models", label: "A model per bot", note: "Pick the AI, model and effort", icon: "dial" },
        ],
      },
    ],
    card: { kind: "call", href: "/product/calls/", label: "Talk over it", note: "Cut in, and Numo stops and listens." },
  },
  {
    label: "Bots",
    links: [
      { href: "/directory/", label: "Directory", note: `${bots.length} ready-made specialists` },
      { href: "/directory/#make", label: "Make your own", note: "Shape, colour, job and soul" },
    ],
    columns: [
      { label: "Kinds of work", links: kinds, more: { href: "/directory/", label: `All ${bots.length} specialists`, icon: "grid" } },
      { label: "To start with", links: [botLink("Receipts"), botLink("Contracts"), botLink("Code fixer"), botLink("Researcher")] },
    ],
    card: { kind: "maker", href: "/directory/#make", label: "Make your own", note: "Pick a shape and a colour, then give it a job and a soul." },
  },
  {
    label: "Resources",
    links: resources,
    columns: [
      { label: "Get started", links: resources.slice(0, 2) },
      { label: "Open source", links: resources.slice(2) },
    ],
    card: { kind: "build", href: "/download/", label: "Build it with one script", note: "No signed download yet. Four tools, then one script." },
  },
];
