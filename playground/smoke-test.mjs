// Typesets the examples and a test score as the browser does (the page's
// lilytub.js with the built site's wasm and data bundle, the examples
// without a \midi block with the code that gives each score one), and
// checks that they
// give SVG pages and MIDI files, that the test score also gives a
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
const { midiTiming } = await import(pathToFileURL(path.join(here, "src/midi-timing.js")))
const manifest = JSON.parse(fs.readFileSync(path.join(site, "manifest.json"), "utf8"))
const module = await WebAssembly.compile(fs.readFileSync(path.join(site, manifest.wasm)))
const data = unpackData(new Uint8Array(zlib.gunzipSync(fs.readFileSync(path.join(site, manifest.data)))))
const lilytub = new LilyTub(module, data)

const { examples } = await import(pathToFileURL(path.join(here, "src/examples.js")))
const { ADD_MIDI_CODE, hasMidiBlock } = await import(pathToFileURL(path.join(here, "src/add-midi.js")))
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
  const result = await lilytub.compile(example.source, { settings: hasMidiBlock(example.source) ? "" : ADD_MIDI_CODE })
  const problems = result.log.filter(({ line }) => /error|warning|cannot find a font/.test(line))
  const pages = [...result.files.keys()].filter((name) => name.endsWith(".svg"))
  const midis = [...result.files.keys()].filter((name) => /\.midi?$/.test(name))
  if (result.exitCode !== 0 || problems.length || !pages.length || !midis.length) {
    failed = true
    console.error(`FAILED example "${example.name}": exit ${result.exitCode}, ${pages.length} pages, ${midis.length} MIDI files`)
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
  // The playback cursor's marks: the moment of the first note (`c'4`) and
  // of the last (`f2.`, on line 4 too), the staff and the bar line before
  // the last note.
  !svg.includes(`<a data-when="0" data-system="0" data-score="0" style="color:inherit;" ${firstNoteLink}`) &&
    "no moment on the first note in the SVG",
  !/<a data-when="3\/4" [^>]*textedit:\/\/\/work\/score\.ly:4:38:/.test(svg) && "no moment on the last note in the SVG",
  !svg.includes('<g class="lilytub-staff" data-system="0" data-score="0">') && "no staff group in the SVG",
  !svg.includes('<g class="lilytub-bar" data-when="3/4" data-system="0" data-score="0">') && "no bar line group in the SVG",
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
// Played from the last note, `f2.` three seconds in, as the page does when
// it is selected: that note and the tail, and sound from the first chunk.
const laterPlayer = rumpl.player(result.files.get("score.midi") ?? new Uint8Array(), sampleRate, 3)
let laterFrames = 0
let laterPeak = 0
for (;;) {
  const { left } = laterPlayer.render(sampleRate / 2)
  if (!laterFrames) laterPeak = Math.max(...left.map(Math.abs))
  laterFrames += left.length
  if (left.length < sampleRate / 2) break
}
laterPlayer.free()
const laterSeconds = laterFrames / sampleRate
// The WAV download: the same sound as `lilytub audio` writes, 16-bit
// stereo at 44.1 kHz after a 44-byte header.
const wav = rumpl.wav(result.files.get("score.midi") ?? new Uint8Array())
const wavView = new DataView(wav.buffer)
const wavSeconds = (wav.length - 44) / 4 / 44_100
console.log(`wav: ${wav.length} bytes, ${wavSeconds.toFixed(2)} s`)
let notMidiError = ""
try {
  rumpl.player(new TextEncoder().encode("not MIDI"), sampleRate)
} catch (error) {
  notMidiError = error.message
}
// At LilyPond's default tempo, 4 = 60, the last note starts after three
// seconds, at 3/4, and the music ends at 6/4.
const timing = midiTiming(result.files.get("score.midi") ?? new Uint8Array())
failures.push(
  ...[
    !(timing && Math.abs(timing.wholes(3) - 0.75) < 1e-9 && timing.endWholes === 1.5) &&
      `the MIDI file's timing is ${timing && `${timing.wholes(3)} at 3 s, ending at ${timing.endWholes}`}`,
    !(audioSeconds > 8.5 && audioSeconds < 9.5) && `the audio lasts ${audioSeconds} s`,
    !(laterSeconds > 5.5 && laterSeconds < 6.5) && `the audio from 3 s on lasts ${laterSeconds} s`,
    !(laterPeak > 0.01) && `the audio from 3 s on starts silent (peak ${laterPeak})`,
    !(peak > 0.01 && peak <= 1) && `the audio peaks at ${peak}`,
    !notMidiError.includes("MIDI") && `rumpl took text for a MIDI file: ${notMidiError || "no error"}`,
    !(new TextDecoder().decode(wav.subarray(0, 4)) === "RIFF" && wavView.getUint32(24, true) === 44_100) &&
      "the WAV file has no 44.1 kHz RIFF header",
    !(Math.abs(wavSeconds - audioSeconds) < 0.01) && `the WAV file lasts ${wavSeconds} s, the audio ${audioSeconds} s`,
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
// The debugging aids of the Debug menu, each included as the page does:
// a polyphonic score with a slur and a tie should engrave without
// messages, and with all aids, show them.
const { DEBUG_OPTIONS, debugSettings } = await import(pathToFileURL(path.join(here, "src/debug.js")))
const debugSource = String.raw`\version "2.26.0"
\relative { c'4( d e) f~ | f << { g a b } \\ { d,4. e8 } >> | \voiceThree c'4 c \oneVoice c c }
`
for (const { key } of DEBUG_OPTIONS) {
  const debugResult = await lilytub.compile(debugSource, { settings: debugSettings([key]) })
  const debugProblems = debugResult.log.filter(({ line }) => /error|warning/.test(line))
  console.log(`debug ${key}: exit ${debugResult.exitCode}`)
  for (const { line } of debugProblems) console.error(`  ${line}`)
  if (debugResult.exitCode !== 0 || debugProblems.length || !debugResult.files.has("score.svg")) {
    failures.push(`debug ${key}: exit ${debugResult.exitCode}, ${debugProblems.length} messages`)
  }
}
const allDebug = await lilytub.compile(debugSource, { settings: debugSettings(DEBUG_OPTIONS.map(({ key }) => key)) })
const debugSvg = new TextDecoder().decode(allDebug.files.get("score.svg") ?? new Uint8Array())
const plainSvg = new TextDecoder().decode((await lilytub.compile(debugSource)).files.get("score.svg") ?? new Uint8Array())
failures.push(
  ...[
    // \voiceOne (from `\\`), \voiceTwo and \voiceThree in their colours.
    ...["85.0000%, 10.0000%, 10.0000%", "10.0000%, 35.0000%, 90.0000%", "10.0000%, 60.0000%, 20.0000%"]
      .filter((rgb) => !debugSvg.includes(`color="rgba(${rgb}, 100.0000%)"`))
      .map((rgb) => `debug: no voice in rgb(${rgb})`),
    !debugSvg.includes("top-margin") && "debug: no spacing annotations",
    !(debugSvg.length > 2 * plainSvg.length) && "debug: no more drawn with all aids than without",
    plainSvg.includes("top-margin") && "debug: the aids of one run are left in the next",
  ].filter(Boolean),
)

// The Articulate checkbox: the \midi block's music is articulated (the
// prall played as four notes and the staccato shortened, so the MIDI file
// grows), the pages are as without it, and the next run is plain again.
const { ARTICULATE_CODE, usesArticulate } = await import(pathToFileURL(path.join(here, "src/articulate.js")))
// The checkbox shows the setting as on, and the page includes nothing,
// when the source applies \articulate itself: commands only, not the
// word in comments, strings, Scheme code or longer command names.
for (const [text, expected] of [
  [String.raw`\include "articulate.ly" \score { \articulate \music \midi { } }`, true],
  [String.raw`{ \articulate{ c'4 } }`, true],
  [String.raw`\include "articulate.ly" % \articulate
%{ \articulate %} \markup "\\articulate" #(articulate m) \articulate-foo { c'4 }`, false],
]) {
  if (usesArticulate(text) !== expected) failures.push(`usesArticulate(${JSON.stringify(text)}) is not ${expected}`)
}
const articulateSource = String.raw`\version "2.26.0"
\score { \relative { c''4\prall d-. e( f) } \layout { } \midi { } }
`
const articulated = await lilytub.compile(articulateSource, { settings: ARTICULATE_CODE })
const articulateProblems = articulated.log.filter(({ line }) => /error|warning/.test(line))
for (const { line } of articulateProblems) console.error(`  ${line}`)
const plainArticulate = await lilytub.compile(articulateSource)
const sizeOf = (r, name) => r.files.get(name)?.length ?? 0
const sameSvg = Buffer.from(articulated.files.get("score.svg") ?? []).equals(
  Buffer.from(plainArticulate.files.get("score.svg") ?? []),
)
console.log(`articulate: exit ${articulated.exitCode}, MIDI ${sizeOf(plainArticulate, "score.midi")} → ${sizeOf(articulated, "score.midi")} bytes`)
failures.push(
  ...[
    (articulated.exitCode !== 0 || articulateProblems.length) &&
      `articulate: exit ${articulated.exitCode}, ${articulateProblems.length} messages`,
    !(sizeOf(articulated, "score.midi") > sizeOf(plainArticulate, "score.midi") && sizeOf(plainArticulate, "score.midi") > 0) &&
      "articulate: the MIDI file is not articulated",
    !(sameSvg && articulated.files.has("score.svg")) && "articulate: the SVG page differs from the one without it",
  ].filter(Boolean),
)
// A file that includes articulate.ly but does not use it is articulated,
// as if it put the music through \articulate itself (in a variable, which
// the score copies); one that does is left as it is.
const articulateFile = (midiMusic) => String.raw`\version "2.26.0"
\include "articulate.ly"
music = \relative { c''8\prall d-. e( f) g4\mordent r | c,1 | }
\score { \music \layout { } }
\score { ${midiMusic} \midi { } }
`
const midiOf = async (source, settings) => {
  const r = await lilytub.compile(source, { settings })
  const problems = r.log.filter(({ line }) => /error|warning/.test(line))
  for (const { line } of problems) console.error(`  ${line}`)
  if (r.exitCode !== 0 || problems.length) failures.push(`articulate: exit ${r.exitCode}, ${problems.length} messages`)
  return Buffer.from(r.files.get("score.midi") ?? [])
}
const byHand = await midiOf(articulateFile(String.raw`\articulate \music`))
failures.push(
  ...[
    !(await midiOf(articulateFile(String.raw`\music`), ARTICULATE_CODE)).equals(byHand) &&
      "articulate: a file including articulate.ly is not played as with \\articulate",
    !(await midiOf(articulateFile(String.raw`\articulate \music`), ARTICULATE_CODE)).equals(byHand) &&
      "articulate: music already through \\articulate is articulated again",
  ].filter(Boolean),
)

// lilytub-playback.ly, which the page includes for the MIDI output, makes
// it play tempo words (Tempo_word_performer): the rit. adds tempo changes,
// so the MIDI file grows, and the pages are as without it.
const tempoWordSource = String.raw`\version "2.26.0"
\score { \relative { c''4 d^\markup \italic "rit." e f | g1 } \layout { } \midi { } }
`
const PLAYBACK = String.raw`\include "lilytub-playback.ly"
`
const played = await lilytub.compile(tempoWordSource, { settings: PLAYBACK })
const notPlayed = await lilytub.compile(tempoWordSource)
console.log(`tempo words: exit ${played.exitCode}, MIDI ${sizeOf(notPlayed, "score.midi")} → ${sizeOf(played, "score.midi")} bytes`)
failures.push(
  ...[
    (played.exitCode !== 0 || played.log.some(({ line }) => /error|warning/.test(line))) &&
      `tempo words: exit ${played.exitCode}`,
    !(sizeOf(played, "score.midi") > sizeOf(notPlayed, "score.midi")) && "tempo words: the rit. is not played",
    !Buffer.from(played.files.get("score.svg") ?? []).equals(Buffer.from(notPlayed.files.get("score.svg") ?? [])) &&
      "tempo words: the SVG page differs from the one without them",
  ].filter(Boolean),
)

// Each score without a \midi block gets one, and keeps its pages: bare
// music, a \score with only \layout, one with no output definitions, and
// one in a \book, with and without \articulate (which then articulates
// the scores given a \midi block).
const noMidiSource = String.raw`\version "2.26.0"
\relative { c''4\prall d-. e( f) }
\score { \relative { g'2 a } \layout { } }
\score { \relative { b'1 } }
\book { \score { { c''1 } } }
`
const plainNoMidi = await lilytub.compile(noMidiSource)
for (const [label, settings] of [
  ["add-midi", ADD_MIDI_CODE],
  ["add-midi with articulate", ARTICULATE_CODE + ADD_MIDI_CODE],
]) {
  const r = await lilytub.compile(noMidiSource, { settings })
  const problems = r.log.filter(({ line }) => /error|warning/.test(line))
  for (const { line } of problems) console.error(`  ${line}`)
  const midis = [...r.files.keys()].filter((name) => /\.midi?$/.test(name)).sort()
  const svgs = (result) => [...result.files.keys()].filter((name) => name.endsWith(".svg")).sort()
  const sameSvgs =
    JSON.stringify(svgs(r)) === JSON.stringify(svgs(plainNoMidi)) &&
    svgs(r).every((name) => Buffer.from(r.files.get(name)).equals(Buffer.from(plainNoMidi.files.get(name))))
  console.log(`${label}: exit ${r.exitCode}, ${midis.join(", ")}`)
  failures.push(
    ...[
      (r.exitCode !== 0 || problems.length) && `${label}: exit ${r.exitCode}, ${problems.length} messages`,
      midis.length !== 4 && `${label}: ${midis.length} MIDI files, not 4`,
      !(sameSvgs && svgs(r).length) && `${label}: the SVG pages differ from those without it`,
    ].filter(Boolean),
  )
}

// A source with a \midi block of its own gets no others: the page leaves
// out the code then, so that of a score with only a \layout block for the
// pages and another with only a \midi block for the sound, only the second
// is played, and the cursor can follow it.  Commands only count, not the
// word in comments, strings or longer command names.
for (const [text, expected] of [
  [String.raw`\score { { c'4 } \layout { } } \score { { c'4 } \midi { } }`, true],
  [String.raw`m = \midi { \tempo 4 = 80 }`, true],
  [String.raw`% \midi
%{ \midi %} \markup "\\midi" \midiFoo { c'4 }`, false],
]) {
  if (hasMidiBlock(text) !== expected) failures.push(`hasMidiBlock(${JSON.stringify(text)}) is not ${expected}`)
}
const splitSource = String.raw`\version "2.26.0"
music = \relative { c''4 d e f }
\score { \music \layout { } }
\score { \unfoldRepeats \music \midi { } }
`
{
  const r = await lilytub.compile(splitSource, { settings: hasMidiBlock(splitSource) ? "" : ADD_MIDI_CODE })
  const midis = [...r.files.keys()].filter((name) => /\.midi?$/.test(name))
  console.log(`split layout and midi: exit ${r.exitCode}, ${midis.join(", ")}`)
  if (r.exitCode !== 0 || midis.length !== 1) failures.push(`split layout and midi: exit ${r.exitCode}, ${midis.length} MIDI files, not 1`)
}

// Which score each MIDI file is of, for the playback cursor: a score
// writes one per \midi block, also when \articulate splits it or the page
// gives it the \midi block.
const { MIDI_SCORES_CODE, MIDI_SCORES_FILE, midiScores } = await import(
  pathToFileURL(path.join(here, "src/midi-scores.js"))
)
for (const [label, text, settings, expected] of [
  [
    "two \\midi blocks",
    String.raw`\version "2.26.0"
\score { { c''1 } \layout { } \midi { } \midi { \tempo 4 = 140 } }
\score { { d''1 } \layout { } }
\score { { e''1 } \midi { } }
`,
    ARTICULATE_CODE,
    [2, 1],
  ],
  ["added \\midi blocks", noMidiSource, ARTICULATE_CODE + ADD_MIDI_CODE, [1, 1, 1, 1]],
]) {
  const r = await lilytub.compile(text, { settings: MIDI_SCORES_CODE + settings })
  const scores = midiScores(r.files.get(MIDI_SCORES_FILE))
  const midis = [...r.files.keys()].filter((name) => /\.midi?$/.test(name))
  console.log(`MIDI scores, ${label}: exit ${r.exitCode}, ${JSON.stringify(scores)}, ${midis.length} MIDI files`)
  if (r.exitCode !== 0 || JSON.stringify(scores) !== JSON.stringify(expected) || midis.length !== expected.reduce((a, b) => a + b)) {
    failures.push(`MIDI scores, ${label}: ${JSON.stringify(scores)}, not ${JSON.stringify(expected)}`)
  }
}

// Where the cursor is in repeats played unfolded: by \articulate, or by
// \unfoldRepeats in a score of its own, but not in a MIDI file that plays
// them as written.  The volta repeat's body is played again two whole
// notes in and the second alternative three: \repeat unfold makes copies
// of a note, but no jump.  A score with no volta repeat gets no map.
const { REPEAT_MAP_CODE, REPEAT_MAP_FILE, repeatMap, writtenTiming } = await import(
  pathToFileURL(path.join(here, "src/repeat-map.js"))
)
const repeatMusic = String.raw`music = \relative { \repeat volta 2 { \repeat unfold 2 c''4 d2 } \alternative { { e1 } { f1 } } g1 }`
for (const [label, text, settings, expected] of [
  [
    "with articulate",
    `\\version "2.26.0"\n${repeatMusic}\n\\score { \\music \\layout { } \\midi { } }\n`,
    ARTICULATE_CODE,
    // Played, the first alternative ends at 2, and the body after it at 1.
    {
      points: "0:0 2:0 3:2",
      end: 4,
      at: [[1.5, 1.5], [2.5, 0.5], [3.5, 2.5]],
      from: [[2.5, 3.5]],
      ends: [[1.5, 2], [2.5, 1], [3.5, null]],
    },
  ],
  [
    "with \\unfoldRepeats",
    `\\version "2.26.0"\n${repeatMusic}\n\\score { \\music \\layout { } }\n\\score { \\unfoldRepeats \\music \\midi { } }\n`,
    "",
    { points: "0:0 2:0 3:2", end: 4, at: [[2.5, 0.5]], from: [[2.5, 3.5]] },
  ],
  [
    "as written",
    `\\version "2.26.0"\n${repeatMusic}\n\\score { \\music \\layout { } \\midi { } }\n`,
    "",
    { points: "0:0 2:0 3:2", end: 4, at: [[2.5, 2.5]], from: [[2.5, 2.5]] },
  ],
  ["no volta repeat", String.raw`\version "2.26.0" { \repeat unfold 2 c''1 }`, ARTICULATE_CODE, null],
]) {
  const r = await lilytub.compile(text, { settings: MIDI_SCORES_CODE + REPEAT_MAP_CODE + settings })
  const map = repeatMap(r.files.get(REPEAT_MAP_FILE))
  const timing = writtenTiming(midiTiming(r.files.get("score.midi") ?? new Uint8Array()), map)
  const points = map?.points.map(({ played, written }) => `${played}:${written}`).join(" ")
  const problems = r.log.filter(({ line }) => /error|warning/.test(line)).map(({ line }) => line)
  // At the default tempo, 4 = 60, a whole note lasts four seconds.
  const round = (n) => Math.round(n * 1e6) / 1e6
  const at = (expected?.at ?? []).map(([played]) => [played, timing && round(timing.wholes(played * 4))])
  const from = (expected?.from ?? []).map(([written]) => [written, timing && round(timing.seconds(written) / 4)])
  const ends = (expected?.ends ?? []).map(([played]) => [played, timing?.stretchEnd?.(played * 4)])
  console.log(`repeat map, ${label}: exit ${r.exitCode}, ${points ?? "none"}, ${JSON.stringify(at)}, ${JSON.stringify(from)}`)
  failures.push(
    ...[
      (r.exitCode !== 0 || problems.length) && `repeat map, ${label}: exit ${r.exitCode}, ${problems.join("; ")}`,
      expected === null && map && `repeat map, ${label}: a map, ${points}`,
      expected && points !== expected.points && `repeat map, ${label}: the points are ${points}, not ${expected.points}`,
      expected && timing?.endWholes !== expected.end && `repeat map, ${label}: the music ends at ${timing?.endWholes}`,
      expected &&
        JSON.stringify(at) !== JSON.stringify(expected.at) &&
        `repeat map, ${label}: played, then written, ${JSON.stringify(at)}, not ${JSON.stringify(expected.at)}`,
      expected?.ends &&
        JSON.stringify(ends) !== JSON.stringify(expected.ends) &&
        `repeat map, ${label}: the stretches played end at ${JSON.stringify(ends)}, not ${JSON.stringify(expected.ends)}`,
      expected &&
        JSON.stringify(from) !== JSON.stringify(expected.from) &&
        `repeat map, ${label}: written, then played, ${JSON.stringify(from)}, not ${JSON.stringify(expected.from)}`,
    ].filter(Boolean),
  )
}

// The transpose buttons: every score is transposed once, whichever
// handlers pass it on (bare music, a \score shared by a variable, one in
// a \book, with and without the \midi blocks the page adds and with
// \articulate), its chord names with it, and the point-and-click links
// still point into the source.
const { transposeCode } = await import(pathToFileURL(path.join(here, "src/transpose.js")))
const transposeSource = String.raw`\version "2.26.0"
music = \relative { \key g \major g'4 a b c }
\score { << \chords { g1 } \new Staff \music >> \layout { } \midi { } }
\book { \score { \music } }
\relative { c''1 }
`
/** The keys of the MIDI files' note-on events, in order, file by file. */
function midiNotes(r) {
  return [...r.files.keys()]
    .filter((name) => /\.midi?$/.test(name))
    .sort()
    .flatMap((name) => {
      const b = r.files.get(name)
      const notes = []
      for (let p = 14; p < b.length; ) {
        const end = p + 8 + new DataView(b.buffer, b.byteOffset + p + 4, 4).getUint32(0)
        let i = p + 8
        let running = 0
        const vlq = () => {
          let v = 0
          let c
          do {
            c = b[i++]
            v = (v << 7) | (c & 127)
          } while (c & 128)
          return v
        }
        while (i < end) {
          vlq()
          let status = b[i]
          if (status & 128) i++
          else status = running
          running = status
          if (status === 0xff || status === 0xf0 || status === 0xf7) {
            if (status === 0xff) i++ // The meta event's type.
            const length = vlq()
            i += length
          } else {
            const kind = status & 0xf0
            if (kind === 0x90 && b[i + 1]) notes.push(b[i])
            i += kind === 0xc0 || kind === 0xd0 ? 1 : 2
          }
        }
        p = end
      }
      return notes
    })
}
for (const [label, settings] of [
  ["", ""],
  [" with add-midi", ADD_MIDI_CODE],
  [" with articulate and add-midi", MIDI_SCORES_CODE + ARTICULATE_CODE + "TRANSPOSE" + ADD_MIDI_CODE],
  [" before add-midi", "TRANSPOSE" + ADD_MIDI_CODE],
  [" after add-midi", ADD_MIDI_CODE + "TRANSPOSE"],
]) {
  const run = (semitones) => {
    const code = transposeCode(semitones)
    return lilytub.compile(transposeSource, {
      settings: settings.includes("TRANSPOSE") ? settings.replace("TRANSPOSE", code) : code + settings,
    })
  }
  const plain = await run(0)
  const r = await run(-3)
  const problems = r.log.filter(({ line }) => /error|warning/.test(line))
  for (const { line } of problems) console.error(`  ${line}`)
  const before = midiNotes(plain)
  const after = midiNotes(r)
  const svg = [...r.files.keys()]
    .filter((name) => name.endsWith(".svg"))
    .map((name) => new TextDecoder().decode(r.files.get(name)))
    .join("\n")
  console.log(`transpose${label}: exit ${r.exitCode}, ${before.join(" ")} → ${after.join(" ")}`)
  failures.push(
    ...[
      (r.exitCode !== 0 || problems.length) && `transpose${label}: exit ${r.exitCode}, ${problems.length} messages`,
      !(before.length && after.length === before.length && after.every((key, i) => key === before[i] - 3)) &&
        `transpose${label}: the MIDI notes are ${after.join(" ")}, not ${before.map((key) => key - 3).join(" ")}`,
      // G down a minor third.
      !svg.includes(">E</tspan>") && `transpose${label}: no E chord name`,
      !svg.includes("textedit:///work/score.ly:2:") && `transpose${label}: no point-and-click link into the source`,
    ].filter(Boolean),
  )
}

// The messages the page shows as the editor's diagnostics.
const errorResult = await lilytub.compile(`\\version "2.26.0"\n{ c'4 \\undefinedThing d' }\n`)
if (!errorResult.log.some(({ line }) => /^\/work\/score\.ly:2:7: error:/.test(line))) {
  failures.push("no `score.ly:2:7: error:` message for an undefined command")
  for (const { line } of errorResult.log) console.error(`  ${line}`)
}

if (failed) failures.push("an example failed")
if (failures.length) {
  console.error(`FAILED: ${failures.join("; ")}`)
  process.exit(1)
}
console.log("OK")
