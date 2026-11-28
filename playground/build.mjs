// Assembles the playground site: the static files, the WASI shim, the
// lilytub binary built for wasm32-wasip1 and LilyTub's data tree packed
// into one gzipped bundle.
//
// Usage: node build.mjs [WASM] [OUT_DIR]

import fs from "node:fs"
import path from "node:path"
import zlib from "node:zlib"
import crypto from "node:crypto"
import { fileURLToPath } from "node:url"

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.dirname(here)
const wasmPath = path.resolve(
  process.argv[2] ?? path.join(root, "target/wasm32-wasip1/release/lilytub.wasm"),
)
const outDir = path.resolve(process.argv[3] ?? path.join(root, "target/playground"))
const dataDir = path.join(root, "crates/lilytub/data")

/** Every file under `dir`, as paths relative to it, sorted. */
function walk(dir, prefix = "") {
  return fs
    .readdirSync(dir, { withFileTypes: true })
    .flatMap((entry) => {
      const rel = prefix + entry.name
      if (entry.isDirectory()) return walk(path.join(dir, entry.name), `${rel}/`)
      if (entry.name === "GNUmakefile" || entry.name === ".DS_Store") return []
      return [rel]
    })
    .sort()
}

/** The format `unpackData` in src/lilytub.js reads. */
function packData() {
  const files = walk(dataDir).map((rel) => [rel, fs.readFileSync(path.join(dataDir, rel))])
  const header = Buffer.from(JSON.stringify(files.map(([rel, data]) => [rel, data.length])))
  const length = Buffer.alloc(4)
  length.writeUInt32LE(header.length)
  return zlib.gzipSync(Buffer.concat([length, header, ...files.map(([, data]) => data)]), {
    level: 9,
  })
}

/** Writes `data` under a name containing its hash, so that a new build
 * never meets a stale copy in a cache, and returns that name. */
function writeHashed(name, data) {
  const hash = crypto.createHash("sha256").update(data).digest("hex").slice(0, 12)
  const ext = name.slice(name.indexOf("."))
  const hashed = `${name.slice(0, name.indexOf("."))}-${hash}${ext}`
  fs.writeFileSync(path.join(outDir, hashed), data)
  return hashed
}

if (!fs.existsSync(wasmPath)) {
  console.error(`${wasmPath} is missing; build it with \`make playground-wasm\``)
  process.exit(1)
}

fs.rmSync(outDir, { recursive: true, force: true })
fs.mkdirSync(outDir, { recursive: true })
fs.cpSync(path.join(here, "src"), outDir, { recursive: true })
fs.cpSync(
  path.join(here, "node_modules/@bjorn3/browser_wasi_shim/dist"),
  path.join(outDir, "vendor/browser_wasi_shim"),
  { recursive: true, filter: (src) => !src.endsWith(".tsbuildinfo") },
)
fs.copyFileSync(path.join(root, "icon.png"), path.join(outDir, "icon.png"))

const version = JSON.parse(
  fs.readFileSync(path.join(root, "Cargo.toml"), "utf8").match(/^version = (".*")$/m)[1],
)
const manifest = {
  version,
  wasm: writeHashed("lilytub.wasm", fs.readFileSync(wasmPath)),
  data: writeHashed("data.bin.gz", packData()),
}
fs.writeFileSync(path.join(outDir, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`)
// GitHub Pages would otherwise run the site through Jekyll.
fs.writeFileSync(path.join(outDir, ".nojekyll"), "")

for (const name of [manifest.wasm, manifest.data]) {
  const size = fs.statSync(path.join(outDir, name)).size
  console.log(`${name}: ${(size / 1e6).toFixed(1)} MB`)
}
console.log(`Wrote ${outDir}`)
