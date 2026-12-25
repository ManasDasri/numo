// Serves the built site and the demo function together on localhost, the way Vercel would.
// node scripts/serve.mjs [port]
import { createServer } from "node:http";
import { readFile, stat } from "node:fs/promises";
import { existsSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { Readable } from "node:stream";

const here = new URL("..", import.meta.url).pathname;
if (existsSync(join(here, ".env.local"))) process.loadEnvFile(join(here, ".env.local"));
const { POST, GET } = await import("../api/plan.mjs");
const dist = join(here, "dist");
const port = Number(process.argv[2] ?? 4330);
const types = { ".html": "text/html; charset=utf-8", ".css": "text/css", ".js": "text/javascript", ".mjs": "text/javascript", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".jpg": "image/jpeg", ".woff2": "font/woff2", ".xml": "application/xml", ".txt": "text/plain; charset=utf-8", ".webp": "image/webp" };

createServer(async (req, res) => {
  const url = new URL(req.url, `http://${req.headers.host}`);
  if (url.pathname === "/api/plan") {
    const request = new Request(url, { method: req.method, headers: req.headers, body: req.method === "POST" ? Readable.toWeb(req) : undefined, duplex: "half" });
    const response = req.method === "POST" ? await POST(request) : GET();
    res.writeHead(response.status, Object.fromEntries(response.headers));
    return res.end(await response.text());
  }
  let path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
  let file = join(dist, path);
  try {
    if ((await stat(file)).isDirectory()) {
      if (!path.endsWith("/")) { res.writeHead(301, { location: `${path}/${url.search}` }); return res.end(); }
      file = join(file, "index.html");
    }
    const body = await readFile(file);
    res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    res.end(body);
  } catch {
    res.writeHead(404, { "content-type": types[".html"] });
    res.end(await readFile(join(dist, "404.html")).catch(() => "Not found"));
  }
}).listen(port, "127.0.0.1", () => console.log(`http://localhost:${port}`));
