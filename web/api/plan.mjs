// POST /api/plan: plans the website demo's pretend folder. Public, so it guards the key: same
// origin, JSON only, a short ask, a per-visitor limit, and a shared hourly budget of model calls.
// What visitors type is never logged.
import { plan, prepared, fixed, screen, PROVIDER } from "../server/plan.mjs";
import { limits as makeLimits, visitorOf } from "../server/limits.mjs";
import { MAX_ASK } from "../src/data/folder.mjs";

const json = (status, body) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", "x-content-type-options": "nosniff" } });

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

export function makeHandler({ limits = makeLimits(), key = () => process.env[PROVIDER.keyName] } = {}) {
  return async function POST(request) {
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
    const ask = body.ask.slice(0, MAX_ASK + 1);
    // Our own fixed lines cost nothing, so they don't count against anyone.
    const reason = screen(ask);
    if (reason) return json(200, fixed(reason));
    if (!key()) return json(200, prepared(ask, "no-key"));
    if (!limits.visitor(visitorOf(request))) return json(200, prepared(ask, "busy"));
    return json(200, await plan(ask, key(), () => limits.spend()));
  };
}

export const POST = makeHandler();

export function GET() {
  return json(405, { error: "Use POST." });
}
