// POST /api/plan: plans the website demo's pretend folder. Public, so it guards the key: same
// origin, JSON only, a short ask, and a per-visitor limit. What visitors type is never logged.
import { plan, PROVIDER } from "../server/plan.mjs";
import { MAX_ASK } from "../src/data/folder.mjs";

// Per instance only: each serverless instance keeps its own counts.
const seen = new Map();
const LIMITS = [[60_000, 5], [3_600_000, 30]];
let hour = { start: Date.now(), count: 0 };
const ALL_PER_HOUR = 400;

const json = (status, body) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", "x-content-type-options": "nosniff" } });

function limited(ip) {
  const now = Date.now();
  if (now - hour.start > 3_600_000) hour = { start: now, count: 0 };
  if (++hour.count > ALL_PER_HOUR) return true;
  const times = (seen.get(ip) ?? []).filter((time) => now - time < 3_600_000);
  times.push(now);
  seen.set(ip, times);
  if (seen.size > 5000) seen.delete(seen.keys().next().value);
  return LIMITS.some(([span, most]) => times.filter((time) => now - time < span).length > most);
}

function sameOrigin(request) {
  const origin = request.headers.get("origin");
  const host = request.headers.get("x-forwarded-host") ?? request.headers.get("host");
  if (!origin || !host) return false;
  try {
    if (new URL(origin).host !== host) return false;
  } catch {
    return false;
  }
  const site = request.headers.get("sec-fetch-site");
  return !site || site === "same-origin";
}

export async function POST(request) {
  if (!sameOrigin(request)) return json(403, { error: "This only answers the Numo website." });
  if (!(request.headers.get("content-type") ?? "").startsWith("application/json")) return json(415, { error: "Send JSON." });
  if (Number(request.headers.get("content-length") ?? 0) > 2048) return json(413, { error: "Too long." });
  let body;
  try {
    const text = await request.text();
    if (text.length > 2048) return json(413, { error: "Too long." });
    body = JSON.parse(text);
  } catch {
    return json(400, { error: "Send JSON." });
  }
  if (!body || typeof body.ask !== "string") return json(400, { error: "Send an ask." });
  const ip = (request.headers.get("x-forwarded-for") ?? "").split(",")[0].trim() || request.headers.get("x-real-ip") || "local";
  const key = limited(ip) ? "" : process.env[PROVIDER.keyName];
  const answer = await plan(body.ask.slice(0, MAX_ASK + 1), key);
  if (!key && answer.mode === "prepared") answer.note = process.env[PROVIDER.keyName] ? "busy" : "no-key";
  return json(200, answer);
}

export function GET() {
  return json(405, { error: "Use POST." });
}
