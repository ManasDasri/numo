export type Link = { href: string; label: string; note?: string };
export type Group = { label: string; links: Link[]; feature?: Link };

export const REPO = "https://github.com/ManasDasri/numo";
export const SPONSOR = "https://github.com/sponsors/ManasDasri";

// The menus, and the footer's columns. Only pages that exist are listed.
export const GROUPS: Group[] = [
  {
    label: "Product",
    links: [
      { href: "/product/calls/", label: "Calls", note: "Talk, cut in, carry on" },
      { href: "/product/team/", label: "One assistant, a team", note: "Specialists work behind Numo" },
      { href: "/product/memory/", label: "Memory", note: "Kept, shown, and yours to change" },
      { href: "/product/permissions/", label: "Permissions", note: "One folder, and it asks first" },
      { href: "/product/local/", label: "Native and local", note: "Rust, and what leaves your Mac" },
    ],
    feature: { href: "/app/", label: "Try it in your browser", note: "With your own Anthropic API key" },
  },
  {
    label: "Bots",
    links: [
      { href: "/directory/", label: "Directory", note: "24 ready-made specialists" },
      { href: "/directory/#make", label: "Make your own", note: "Shape, colour, job and soul" },
    ],
  },
  {
    label: "Resources",
    links: [
      { href: "/download/", label: "Get Numo", note: "Build it for your Mac" },
      { href: `${REPO}/blob/main/SECURITY.md`, label: "Security and privacy", note: "What leaves your Mac" },
      { href: REPO, label: "Source code", note: "Apache-2.0 on GitHub" },
      { href: SPONSOR, label: "Sponsor", note: "From $7 a month" },
    ],
  },
];
