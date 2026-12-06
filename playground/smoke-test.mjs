// Typesets the examples and a test score as the browser does (the page's
// lilytub.js with the built site's wasm and data bundle), and checks that
// they give SVG pages and MIDI files, that the test score also gives a
// PDF file, both full-page and cropped, and that rumpl plays its MIDI file.
//
// Usage: node smoke-test.mjs [SITE_DIR]

import fs from "node:fs"
import path from "node:path"
import zlib from "node:zlib"
import { fileURLToPath, pathToFileURL } from "node:url"

const here = path.dirname(fileURLToPath(import.meta.url))
const site = path.resolve(process.argv[2] ?? path.join(here, "../target/playground"))
const { LilyTub, unpackData } = await import(pathToFileURL(path.join(here, "src/lilytub.js")))
const { Rumpl } = await import(pathToFileURL(path.join(here, "src/rumpl.js")))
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
const croppedSvg = new TextDecoder().decode(result.files.get("score.cropped.svg") ?? new Uint8Array())
// The page selects a clicked grob's source by its point-and-click link:
// here the first note, the `c'4` on line 4.
const firstNoteLink = 'xlink:href="textedit:///work/score.ly:4:24:'
const failures = [
  result.exitCode !== 0 && `exit code ${result.exitCode}`,
  !svg.includes("<svg") && "no SVG page",
  !svg.includes(firstNoteLink) && "no point-and-click link to the first note in the SVG",
  !croppedSvg.includes(firstNoteLink) && "no point-and-click link to the first note in the cropped SVG",
  // Its head and its stem (which the head caused) both link to it.
  svg.split(firstNoteLink).length - 1 < 2 && "no point-and-click link to the first note's stem in the SVG",
  !svg.includes("Smoke test") && "the title is missing from the SVG",
  !result.files.has("score.midi") && "no MIDI file",
  result.log.some(({ line }) => line.includes("cannot find a font")) && "a font is missing",
].filter(Boolean)

// The score's MIDI file, played as the page plays it: rendered with rumpl
// in chunks.  Its six quarter notes last six seconds at the default tempo,
// and three seconds of tail follow.
const rumpl = new Rumpl(await WebAssembly.compile(fs.readFileSync(path.join(site, manifest.audio))))
const sampleRate = 48_000
const audioStarted = performance.now()
const player = rumpl.player(result.files.get("score.midi") ?? new Uint8Array(), sampleRate)
let frames = 0
let peak = 0
for (;;) {
  const { left, right } = player.render(sampleRate / 2)
  for (let i = 0; i < left.length; i++) peak = Math.max(peak, Math.abs(left[i]), Math.abs(right[i]))
  frames += left.length
  if (left.length < sampleRate / 2) break
}
player.free()
const audioSeconds = frames / sampleRate
const audioElapsed = Math.round(performance.now() - audioStarted)
console.log(`audio: ${audioSeconds.toFixed(2)} s in ${audioElapsed} ms, peak ${peak.toFixed(3)}`)
let notMidiError = ""
try {
  rumpl.player(new TextEncoder().encode("not MIDI"), sampleRate)
} catch (error) {
  notMidiError = error.message
}
failures.push(
  ...[
    !(audioSeconds > 8.5 && audioSeconds < 9.5) && `the audio lasts ${audioSeconds} s`,
    !(peak > 0.01 && peak <= 1) && `the audio peaks at ${peak}`,
    !notMidiError.includes("MIDI") && `rumpl took text for a MIDI file: ${notMidiError || "no error"}`,
  ].filter(Boolean),
)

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

const croppedResult = await lilytub.compile(source, { format: "pdf", crop: true })
const croppedBytes = croppedResult.files.get("score.cropped.pdf") ?? new Uint8Array()
const cropped = new TextDecoder("latin1").decode(croppedBytes)
const croppedProblems = croppedResult.log.filter(({ line }) => /error|warning|cannot find a font/.test(line))
// The page of the cropped PDF is about as high as the one system.  Its
// MediaBox is in a compressed object stream.
const inflated = [...cropped.matchAll(/stream\r?\n/g)]
  .map(({ index, 0: keyword }) => {
    try {
      return zlib.inflateSync(croppedBytes.subarray(index + keyword.length)).toString("latin1")
    } catch {
      return ""
    }
  })
  .join("\n")
const [, mediaHeight] = inflated.match(/\/MediaBox\s*\[\s*[\d.]+\s+[\d.]+\s+[\d.]+\s+([\d.]+)\s*\]/) ?? []
console.log(`cropped PDF: exit ${croppedResult.exitCode}, ${cropped.length} bytes, height ${mediaHeight}`)
for (const { line } of croppedProblems) console.error(`  ${line}`)
failures.push(
  ...[
    croppedResult.exitCode !== 0 && `cropped PDF: exit code ${croppedResult.exitCode}`,
    !cropped.startsWith("%PDF-") && "no cropped PDF file",
    !(Number(mediaHeight) > 0 && Number(mediaHeight) < 200) && `the cropped PDF's page is ${mediaHeight} high`,
    croppedProblems.length && "warnings or errors while writing the cropped PDF",
  ].filter(Boolean),
)
if (failed) failures.push("an example failed")
if (failures.length) {
  console.error(`FAILED: ${failures.join("; ")}`)
  process.exit(1)
}
console.log("OK")
