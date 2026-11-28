// Serves the built playground locally.
//
// Usage: node serve.mjs [SITE_DIR] [PORT]

import fs from "node:fs"
import http from "node:http"
import path from "node:path"
import { fileURLToPath } from "node:url"

const here = path.dirname(fileURLToPath(import.meta.url))
const site = path.resolve(process.argv[2] ?? path.join(here, "../target/playground"))
const port = Number(process.argv[3] ?? 8000)

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json",
  ".wasm": "application/wasm",
  ".png": "image/png",
  ".gz": "application/gzip",
}

http
  .createServer((request, response) => {
    const url = new URL(request.url, "http://localhost")
    let file = path.join(site, decodeURIComponent(url.pathname))
    if (!file.startsWith(site)) {
      response.writeHead(403).end()
      return
    }
    if (fs.existsSync(file) && fs.statSync(file).isDirectory()) file = path.join(file, "index.html")
    if (!fs.existsSync(file)) {
      response.writeHead(404).end("Not found")
      return
    }
    response.writeHead(200, {
      "Content-Type": TYPES[path.extname(file)] ?? "application/octet-stream",
      "Cache-Control": "no-cache",
    })
    fs.createReadStream(file).pipe(response)
  })
  .listen(port, () => console.log(`Serving ${site} on http://localhost:${port}/`))
