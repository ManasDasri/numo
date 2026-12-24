import library from "../../../site/library.json";

// The same order as the app's face.rs, so a look means the same bot everywhere.
export const SHAPES = ["Numo", "Circle", "Clover", "Pebble", "Drop", "Star", "Tall", "Dome", "Wide", "Peak", "Onion", "Cloud"];
export const COLORS: [string, string][] = [
  ["Black or white", "#F2F2F2"],
  ["Blue", "#2E6BFF"],
  ["Violet", "#7A4DFF"],
  ["Pink", "#E14FBF"],
  ["Red", "#F7504A"],
  ["Orange", "#FF8126"],
  ["Yellow", "#E9A100"],
  ["Green", "#2BAF59"],
  ["Teal", "#0FA8A0"],
  ["Brown", "#9A6A4A"],
];

export const KINDS = library.kinds;
export const MODELS: Record<string, string> = { "": "Claude's own pick", opus: "Claude Opus", sonnet: "Claude Sonnet", haiku: "Claude Haiku" };
export const SKILLS: Record<string, { name: string; slug: string }> = {
  ponytail: { name: "Ponytail", slug: "ponytail" },
  "ponytail-review": { name: "Ponytail review", slug: "ponytail-review" },
  "ponytail-audit": { name: "Ponytail audit", slug: "ponytail-audit" },
};

export type LibraryBot = (typeof library.bots)[number];
export type Bot = LibraryBot & { slug: string };

export const slug = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
export const bots: Bot[] = library.bots.map((bot) => ({ ...bot, slug: slug(bot.name) }));
export const NUMO = { name: "Numo", shape: 0, color: 0 };

export const related = (bot: Bot) => bots.filter((other) => other.kind === bot.kind && other !== bot).slice(0, 3);

// Each drawing on a page needs its own gradient id.
export const faces = { drawn: 0 };
