// Typesets the examples and a test score as the browser does (the page's
// lilytub.js with the built site's wasm and data bundle), and checks that
// they give SVG pages and MIDI files, and that the test score also gives a
// PDF file.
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

// The editor's grammar should parse the examples without errors.
const { lilypondLanguage } = await import("codemirror-lang-lilypond")
for (const example of examples) {
  let errors = 0
  lilypondLanguage.parser.parse(example.source).iterate({ enter: (node) => void (node.type.isError && errors++) })
  if (errors) {
    failed = true
    console.error(`FAILED example "${example.name}": ${errors} syntax errors in the editor's grammar`)
  }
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

const pdfStarted = performance.now()
const pdfResult = await lilytub.compile(source, { format: "pdf" })
const pdfElapsed = Math.round(performance.now() - pdfStarted)
const pdf = pdfResult.files.get("score.pdf") ?? new Uint8Array()
const pdfText = new TextDecoder("latin1").decode(pdf)
const pdfProblems = pdfResult.log.filter(({ line }) => /error|warning|cannot find a font/.test(line))
console.log(`PDF: exit ${pdfResult.exitCode} in ${pdfElapsed} ms, ${pdf.length} bytes`)
for (const { line } of pdfProblems) console.error(`  ${line}`)
failures.push(
  ...[
    pdfResult.exitCode !== 0 && `PDF: exit code ${pdfResult.exitCode}`,
    !pdfText.startsWith("%PDF-") && "no PDF file",
    // The font descriptors are in object streams; the font files are not.
    !pdfText.includes("/Subtype/CIDFontType0C") && "no font embedded in the PDF",
    !pdfText.includes("/Type/ObjStm") && "the PDF has no object streams",
    pdfProblems.length && "warnings or errors while writing the PDF",
  ].filter(Boolean),
)
if (failed) failures.push("an example failed")
if (failures.length) {
  console.error(`FAILED: ${failures.join("; ")}`)
  process.exit(1)
}
console.log("OK")
