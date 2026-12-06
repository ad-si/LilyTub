// Assembles LilyTub Studio's page: the playground's (playground/src),
// bundled with esbuild, with studio/src/platform.js in place of the
// playground's platform.js, and rumpl built for wasm32-unknown-unknown
// (crates/playground-audio), which plays the MIDI files.  The scores are
// typeset by the app's native lilytub, so neither lilytub.wasm nor the
// data bundle is needed.
//
// Usage: node build.mjs [AUDIO_WASM] [OUT_DIR]
//
// OUT_DIR defaults to src-tauri/dist.

import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import * as esbuild from "esbuild"

const here = path.dirname(fileURLToPath(import.meta.url))
const root = path.dirname(here)
const playground = path.join(root, "playground/src")
const audioWasmPath = path.resolve(
  process.argv[2] ?? path.join(root, "target/wasm32-unknown-unknown/wasm/lilytub_playground_audio.wasm"),
)
// The app embeds the page from there (see src-tauri/tauri.conf.json),
// and its crate's package includes it.
const outDir = path.resolve(process.argv[3] ?? path.join(here, "src-tauri/dist"))

const version = JSON.parse(fs.readFileSync(path.join(root, "Cargo.toml"), "utf8").match(/^version = (".*")$/m)[1])
// Studio's crate is in a workspace of its own, so its version and those of
// the LilyTub crates it depends on are kept in step by hand.
const studioManifest = fs.readFileSync(path.join(here, "src-tauri/Cargo.toml"), "utf8")
const studioVersions = [
  ["lilytub-studio", studioManifest.match(/^version = "(.*)"$/m)?.[1]],
  ...["lilytub", "lilytub-scheme"].map((name) => [
    name,
    studioManifest.match(new RegExp(`^${name} = \\{[^}]*\\bversion = "(.*?)"`, "m"))?.[1],
  ]),
]
const stale = studioVersions.filter(([, v]) => v !== version)
if (stale.length) {
  const list = stale.map(([name, v]) => `${name} ${v ?? "(none)"}`).join(", ")
  console.error(`studio/src-tauri/Cargo.toml has ${list}; Cargo.toml has ${version}: make them the same`)
  process.exit(1)
}
if (!fs.existsSync(audioWasmPath)) {
  console.error(`${audioWasmPath} is missing; build it with \`make playground-audio-wasm\``)
  process.exit(1)
}

/** Resolves the playground's imports of ./platform.js to Studio's. */
const studioPlatform = {
  name: "studio-platform",
  setup(build) {
    build.onResolve({ filter: /^\.\/platform\.js$/ }, (args) =>
      args.resolveDir === playground ? { path: path.join(here, "src/platform.js") } : undefined,
    )
  },
}

fs.rmSync(outDir, { recursive: true, force: true })
fs.mkdirSync(outDir, { recursive: true })
for (const name of ["style.css", "icon.png"]) {
  fs.copyFileSync(path.join(playground, name), path.join(outDir, name))
}
// The class shows Studio's buttons and hides the browser's (see
// style.css) before the scripts run.
const html = fs
  .readFileSync(path.join(playground, "index.html"), "utf8")
  .replace('<html lang="en">', '<html lang="en" class="studio">')
  .replace(/<title>.*<\/title>/, "<title>LilyTub Studio</title>")
if (!html.includes('class="studio"')) {
  console.error("cannot mark index.html as Studio's")
  process.exit(1)
}
fs.writeFileSync(path.join(outDir, "index.html"), html)

// The audio worker is loaded as `new URL("./audio-worker.js",
// import.meta.url)`, so the bundles keep their names.
await esbuild.build({
  entryPoints: ["app.js", "audio-worker.js"].map((name) => path.join(playground, name)),
  outdir: outDir,
  bundle: true,
  format: "esm",
  target: "es2022",
  minify: true,
  sourcemap: true,
  legalComments: "linked",
  logLevel: "warning",
  plugins: [studioPlatform],
  // The playground's packages, and Studio's (@tauri-apps/api).
  nodePaths: [path.join(root, "playground/node_modules"), path.join(here, "node_modules")],
})

fs.copyFileSync(audioWasmPath, path.join(outDir, "audio.wasm"))
const manifest = { version, audio: "audio.wasm" }
fs.writeFileSync(path.join(outDir, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`)
console.log(`Wrote ${outDir}`)
