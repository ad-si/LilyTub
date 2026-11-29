// Typesets the examples and a test score as the browser does (the page's
// lilytub.js with the built site's wasm and data bundle), and checks that
// they give SVG pages and MIDI files.
//
// Usage: node smoke-test.mjs [SITE_DIR]

import fs from "node:fs"
import path from "node:path"
import zlib from "node:zlib"
import { fileURLToPath, pathToFileURL } from "node:url"

const here = path.dirname(fileURLToPath(import.meta.url))
const site = path.resolve(process.argv[2] ?? path.join(here, "../target/playground"))
const { LilyTub, unpackData } = await import(pathToFileURL(path.join(here, "src/lilytub.js")))
const manifest = JSON.parse(fs.readFileSync(path.join(site, "manifest.json"), "utf8"))
const module = await WebAssembly.compile(fs.readFileSync(path.join(site, manifest.wasm)))
const data = unpackData(new Uint8Array(zlib.gunzipSync(fs.readFileSync(path.join(site, manifest.data)))))
const lilytub = new LilyTub(module, data)

const { examples } = await import(pathToFileURL(path.join(here, "src/examples.js")))
let failed = false

// The editor's tokenizer must get through any input; CodeMirror throws
// when a stream parser stops advancing.
const { lilypondLanguage } = await import(pathToFileURL(path.join(here, "src/lilypond-language.js")))
const { EditorState } = await import("@codemirror/state")
const { ensureSyntaxTree } = await import("@codemirror/language")
for (const doc of [
  ...examples.map((example) => example.source),
  ...["#", "$", "#{ c #}", "#}", "#\n(", "%{ open", '"open', "#(define x", "#'(a . b)", "\\", "##t #-1 #1/2"],
]) {
  ensureSyntaxTree(EditorState.create({ doc, extensions: lilypondLanguage }), doc.length, 5000)
}
for (const example of examples) {
  const result = await lilytub.compile(example.source)
  const problems = result.log.filter(({ line }) => /error|warning|cannot find a font/.test(line))
  const pages = [...result.files.keys()].filter((name) => name.endsWith(".svg"))
  if (result.exitCode !== 0 || problems.length || !pages.length) {
    failed = true
    console.error(`FAILED example "${example.name}": exit ${result.exitCode}, ${pages.length} pages`)
    for (const { line } of problems) console.error(`  ${line}`)
  } else {
    console.log(`example "${example.name}": ${[...result.files.keys()].sort().join(", ")}`)
  }
}

const source = String.raw`\version "2.26.0"
\header { title = "Smoke test" }
\score {
  \relative { \time 3/4 c'4\p( d e) | f2.\fermata | \bar "|." }
  \layout { }
  \midi { }
}
`
const started = performance.now()
const result = await lilytub.compile(source)
const elapsed = Math.round(performance.now() - started)
for (const { stream, line } of result.log) console.log(`[${stream}] ${line}`)
const names = [...result.files.keys()].sort()
console.log(`exit ${result.exitCode} in ${elapsed} ms, files: ${names.join(", ")}`)

const svg = new TextDecoder().decode(result.files.get("score.svg") ?? new Uint8Array())
const failures = [
  result.exitCode !== 0 && `exit code ${result.exitCode}`,
  !svg.includes("<svg") && "no SVG page",
  !svg.includes("Smoke test") && "the title is missing from the SVG",
  !result.files.has("score.midi") && "no MIDI file",
  result.log.some(({ line }) => line.includes("cannot find a font")) && "a font is missing",
].filter(Boolean)
if (failed) failures.push("an example failed")
if (failures.length) {
  console.error(`FAILED: ${failures.join("; ")}`)
  process.exit(1)
}
console.log("OK")
