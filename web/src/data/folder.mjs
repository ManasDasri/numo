// The pretend folder behind the "your turn" demo, shared by the page and the planning function.
// Nothing here touches a real file.

/** @typedef {{ name: string, kind: "invoice" | "receipt" | "contract", from: string, date: string, total: number | null }} File */
/** @typedef {{ from: string, to: string, make: "none" | "totals" | "list" }} Change */

/** @type {File[]} */
export const FILES = [
  { name: "scan_0012.pdf", kind: "invoice", from: "Acme", date: "2026-03-03", total: 120 },
  { name: "IMG_2041.jpg", kind: "receipt", from: "Café Lume", date: "2026-03-09", total: 18.4 },
  { name: "lunch.pdf", kind: "receipt", from: "Noodle Bar", date: "2026-03-21", total: 24 },
  { name: "studio-north.pdf", kind: "invoice", from: "Studio North", date: "2026-04-02", total: 480 },
  { name: "receipt (1).pdf", kind: "receipt", from: "Green Grocer", date: "2026-04-14", total: 62.15 },
  { name: "Acme agreement.docx", kind: "contract", from: "Acme", date: "2026-01-15", total: null },
];

export const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
export const MAX_ASK = 200;
export const MAX_CHANGES = 6;

export const SUGGESTIONS = ["Sort these by month", "Rename the scans by date and sender", "Make a totals file"];
const BY_KIND = "Put receipts and invoices in their own folders";

// Plans written ahead of time, played when the live one can't be, and always labelled as prepared.
/** @type {Record<string, Change[]>} */
export const PREPARED = {
  "Sort these by month": [
    { from: "scan_0012.pdf", to: "March/scan_0012.pdf", make: "none" },
    { from: "IMG_2041.jpg", to: "March/IMG_2041.jpg", make: "none" },
    { from: "lunch.pdf", to: "March/lunch.pdf", make: "none" },
    { from: "studio-north.pdf", to: "April/studio-north.pdf", make: "none" },
    { from: "receipt (1).pdf", to: "April/receipt (1).pdf", make: "none" },
  ],
  "Rename the scans by date and sender": [
    { from: "scan_0012.pdf", to: "2026-03-03 Acme invoice.pdf", make: "none" },
    { from: "IMG_2041.jpg", to: "2026-03-09 Café Lume receipt.jpg", make: "none" },
    { from: "receipt (1).pdf", to: "2026-04-14 Green Grocer receipt.pdf", make: "none" },
  ],
  "Make a totals file": [
    { from: "", to: "totals.csv", make: "totals" },
  ],
  [BY_KIND]: [
    { from: "scan_0012.pdf", to: "Invoices/scan_0012.pdf", make: "none" },
    { from: "studio-north.pdf", to: "Invoices/studio-north.pdf", make: "none" },
    { from: "IMG_2041.jpg", to: "Receipts/IMG_2041.jpg", make: "none" },
    { from: "lunch.pdf", to: "Receipts/lunch.pdf", make: "none" },
    { from: "receipt (1).pdf", to: "Receipts/receipt (1).pdf", make: "none" },
  ],
};

// Our own words for asks the demo won't plan. Never written by the model.
/** @type {Record<string, { line: string, choices: string[] }>} */
export const FIXED = {
  off_topic: { line: "I can only sort this pretend folder. Try one of these:", choices: SUGGESTIONS },
  unclear: { line: "How would you like them sorted?", choices: ["Sort these by month", BY_KIND, "Rename the scans by date and sender"] },
  delete: { line: "I can't delete files here, and Numo's bots can't delete anything in the app either. I can move them into a folder instead.", choices: [BY_KIND, "Sort these by month"] },
  long: { line: "That's longer than I can take here. Try something short, like:", choices: SUGGESTIONS },
};

const money = (n) => n.toFixed(2);

// What a made file holds, worked out from the pretend files, so it always matches them.
/** @param {"totals" | "list"} make */
export function contentFor(make) {
  if (make === "totals") {
    const rows = FILES.filter((file) => file.total !== null);
    const sum = rows.reduce((total, file) => total + /** @type {number} */ (file.total), 0);
    return ["date,from,kind,total", ...rows.map((file) => `${file.date},${file.from},${file.kind},${money(/** @type {number} */ (file.total))}`), `,,all,${money(sum)}`].join("\n");
  }
  return FILES.map((file) => `- ${file.name}: ${file.kind} from ${file.from}, ${file.date}`).join("\n");
}

const count = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const folderOf = (path) => (path.includes("/") ? path.split("/")[0] : "");
const baseOf = (path) => path.split("/").at(-1);
const list = (items) => (items.length < 2 ? items.join("") : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`);

/** How each checked change reads, and one line for the whole set, built from the changes alone. @param {Change[]} changes */
export function describe(changes) {
  const lines = changes.map((change) => {
    if (change.make !== "none") return { verb: "New", text: `${change.to}, ${change.make === "totals" ? "the totals of every receipt and invoice" : "a list of every file"}` };
    const moved = folderOf(change.to) !== folderOf(change.from);
    const renamed = baseOf(change.to) !== baseOf(change.from);
    return { verb: moved && renamed ? "Move and rename" : moved ? "Move" : "Rename", text: `${change.from} → ${change.to}` };
  });
  const moves = changes.filter((change) => change.make === "none" && folderOf(change.to));
  const renames = changes.filter((change) => change.make === "none" && !folderOf(change.to));
  const made = changes.filter((change) => change.make !== "none");
  const folders = [...new Set(moves.map((change) => folderOf(change.to)))];
  const parts = [
    moves.length ? `move ${count(moves.length, "file")} into ${list(folders)}` : "",
    renames.length ? `rename ${count(renames.length, "file")}` : "",
    made.length ? `make ${list(made.map((change) => change.to))}` : "",
  ].filter(Boolean);
  const summary = list(parts);
  return { lines, summary: summary[0].toUpperCase() + summary.slice(1) + ".", button: `Make ${count(changes.length, "change")}`, undo: `Undo ${count(changes.length, "change")}` };
}

/** What the page shows for a set of checked changes. @param {"live" | "prepared"} mode @param {Change[]} changes @param {string} [note] */
export function shown(mode, changes, note) {
  return { mode, note, ...describe(changes), changes: changes.map((change) => ({ ...change, content: change.make === "none" ? undefined : contentFor(change.make) })) };
}

/** The prepared plan that best fits an ask. @param {string} ask @param {string} [note] */
export function preparedFor(ask, note) {
  const key = /total|sum|add up|csv|spreadsheet|jod/i.test(ask) ? SUGGESTIONS[2] : /renam|name/i.test(ask) ? SUGGESTIONS[1] : /receipt|invoice|kind|type|contract/i.test(ask) ? BY_KIND : SUGGESTIONS[0];
  return shown("prepared", PREPARED[key], note);
}
