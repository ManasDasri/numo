// Rate limits for the demo, kept in memory. Each serverless instance keeps its own, so they slow
// one visitor down but don't add up across instances; a firewall rule and a provider spend cap do.

const HOUR = 3_600_000;

export function limits({ perVisitor = [[60_000, 5], [HOUR, 30]], sharedPerHour = 400, maxVisitors = 5000 } = {}) {
  const seen = new Map();
  let hour = { start: -Infinity, calls: 0 };
  const recent = (times, at) => times.filter((time) => at - time < HOUR);
  const over = (times, at) => perVisitor.some(([span, most]) => times.filter((time) => at - time < span).length >= most);

  // Drop the expired first, then the oldest who aren't held back, and only then anyone.
  function evict(at) {
    for (const [ip, times] of seen) if (!recent(times, at).length) seen.delete(ip);
    for (const [ip, times] of seen) {
      if (seen.size <= maxVisitors) return;
      if (!over(times, at)) seen.delete(ip);
    }
    while (seen.size > maxVisitors) seen.delete(seen.keys().next().value);
  }

  return {
    /** True if this visitor may ask now. Only an allowed ask is recorded. */
    visitor(ip, at = Date.now()) {
      const times = recent(seen.get(ip) ?? [], at);
      if (over(times, at)) return false;
      times.push(at);
      seen.delete(ip);
      seen.set(ip, times);
      if (seen.size > maxVisitors) evict(at);
      return true;
    },
    /** Asked just before each paid call to the model. True if the shared hourly budget allows it. */
    spend(at = Date.now()) {
      if (at - hour.start >= HOUR) hour = { start: at, calls: 0 };
      if (hour.calls >= sharedPerHour) return false;
      hour.calls++;
      return true;
    },
    get calls() { return hour.calls; },
  };
}

/** The visitor's address, from the headers Vercel sets itself. It overwrites what a client sends. */
export function visitorOf(request) {
  const header = request.headers.get("x-vercel-forwarded-for") ?? request.headers.get("x-real-ip");
  return header?.split(",")[0]?.trim() || "local";
}
