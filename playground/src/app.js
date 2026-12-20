import { examples } from "./examples.js"
import { ADD_MIDI_CODE, hasMidiBlock } from "./add-midi.js"
import { ARTICULATE_CODE, usesArticulate } from "./articulate.js"
import { AudioPlayer } from "./audio.js"
import { DEBUG_OPTIONS, debugSettings } from "./debug.js"
import { createEditor } from "./editor.js"
import { midiTiming } from "./midi-timing.js"
import { MIDI_SCORES_CODE, MIDI_SCORES_FILE, midiScores } from "./midi-scores.js"
import { REPEAT_MAP_CODE, REPEAT_MAP_FILE, repeatMap, writtenTiming } from "./repeat-map.js"
import { MAX_SEMITONES, transposeCode, transposedKey } from "./transpose.js"
import * as platform from "./platform.js"

const $ = (id) => document.getElementById(id)
const log = $("log")
const pages = $("pages")
const status = $("status")
const engraveButton = $("engrave")
const auto = $("auto")
const crop = $("crop")
const playButton = $("play")
const articulate = $("articulate")
const articulateLabel = articulate.closest("label")
const articulateTitle = articulateLabel.title
/** Whether the source puts music through \articulate itself. */
let articulatedInSource = false
/** Whether the source has a \midi block of its own: then no score is
 * given one (see add-midi.js). */
let midiInSource = false

/** Shows the Articulate checkbox as on and unchangeable while the source
 * applies \articulate itself (the setting is then not used), and as the
 * user set it otherwise. */
function updateArticulate(text) {
  articulatedInSource = usesArticulate(text, source.syntaxTree() ?? undefined)
  articulate.disabled = articulatedInSource
  articulate.checked = articulatedInSource || (settings.articulate ?? false)
  articulateLabel.classList.toggle("disabled", articulatedInSource)
  articulateLabel.title = articulatedInSource ? "The score applies \\articulate itself" : articulateTitle
}

const { STORAGE_KEY } = platform
/** A run taking longer than this is taken to be stuck. */
const TIMEOUT_MS = 60_000
const AUTO_DELAY_MS = 500

const settings = JSON.parse(localStorage.getItem(`${STORAGE_KEY}:settings`) ?? "{}")
const saveSettings = () => localStorage.setItem(`${STORAGE_KEY}:settings`, JSON.stringify(settings))

// ---------------------------------------------------------------------
// Editor

/** Counts the edits, so that the pages are known to have been engraved
 * from the text as it is (see `highlightSelection`). */
let sourceVersion = 0

const source = createEditor($("editor"), {
  onChange: (text) => {
    sourceVersion++
    localStorage.setItem(`${STORAGE_KEY}:source`, text)
    platform.sourceChanged(text)
    updateArticulate(text)
    midiInSource = hasMidiBlock(text, source.syntaxTree() ?? undefined)
    if (auto.checked) scheduleEngrave()
  },
  onSelect: (range) => {
    selection = range
    highlightSelection()
    scrollToSelection()
  },
  onRun: () => engrave(),
})

function setSource(text) {
  source.value = text
}

const goTo = (line, column) => source.goTo(line, column)

const select = $("examples")
for (const [index, example] of examples.entries()) {
  select.add(new Option(example.name, String(index)))
}
select.addEventListener("change", async () => {
  const example = examples[Number(select.value)]
  select.selectedIndex = 0
  if (!(await platform.confirmReplace())) return
  platform.sourceReplaced()
  setSource(example.source)
  engrave()
})

const openFile = $("open-file")
$("open").addEventListener("click", async () => {
  if (!platform.openDocument) {
    openFile.click()
    return
  }
  const text = await platform.openDocument()
  if (text === null) return
  setSource(text)
  engrave()
})
openFile.addEventListener("change", async () => {
  const [file] = openFile.files
  openFile.value = ""
  if (!file) return
  setSource(await file.text())
  engrave()
})

// ---------------------------------------------------------------------
// Sharing: the source travels in the URL fragment, deflated.

const base64url = {
  encode: (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""),
  decode: (text) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0)),
}

async function transform(bytes, stream) {
  return new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer())
}

async function shareLink(text) {
  const packed = await transform(new TextEncoder().encode(text), new CompressionStream("deflate-raw"))
  const url = new URL(platform.shareBase())
  url.hash = `code=${base64url.encode(packed)}`
  return url.href
}

async function sourceFromHash() {
  const match = location.hash.match(/^#code=([\w-]+)$/)
  if (!match) return null
  try {
    const bytes = await transform(base64url.decode(match[1]), new DecompressionStream("deflate-raw"))
    return new TextDecoder().decode(bytes)
  } catch {
    return null
  }
}

$("share").addEventListener("click", async () => {
  const link = await shareLink(source.value)
  if (!platform.STUDIO) history.replaceState(null, "", link)
  try {
    await navigator.clipboard.writeText(link)
    flash($("share"), "Link copied")
  } catch {
    flash($("share"), "Link in address bar")
  }
})

function flash(button, text) {
  const original = button.textContent
  button.textContent = text
  setTimeout(() => (button.textContent = original), 1500)
}

// ---------------------------------------------------------------------
// Downloads

let output = { pages: [], cropped: [], midi: [], midiScores: [], repeatMap: null }

/** Downloads the files, or in LilyTub Studio saves them where asked, and
 * shows where in the status bar.  `files` is `[{ name, bytes }]`. */
async function save(files, type) {
  try {
    const saved = await platform.saveFiles(files, type)
    if (saved) setFileStatus("Wrote", files.length === 1 ? saved.name : `${files.length} files`, saved.paths)
    else setStatus("Not saved")
    return saved
  } catch (error) {
    setStatus(`Cannot write ${files[0]?.name ?? "the file"}: ${error.message ?? error}`, true)
    return null
  }
}

/** The stem of the downloaded files' names: the score's title (from a
 * plain string, or the first string of a markup), or else "score"; in
 * LilyTub Studio, that of the score's file once it has one. */
const fileStem = (text) => platform.outputStem(titleStem(text))

function titleStem(text) {
  const code = text.replace(/%\{[\s\S]*?%\}/g, "").replace(/%.*$/gm, "")
  const match = code.match(/(?<![\w-])title\s*=\s*(?:#|\\markup\b[^"]*?)?"((?:[^"\\]|\\.)*)"/)
  const title = (match?.[1] ?? "")
    .replace(/\\(.)/g, "$1")
    .replace(/[\x00-\x1f/\\:*?"<>|]+/g, " ")
    .replace(/\s+/g, " ")
    .replace(/^[\s.]+|[\s.]+$/g, "")
    .slice(0, 100)
  return title || "score"
}

$("download-ly").addEventListener("click", () => save([{ name: `${fileStem(source.value)}.ly`, bytes: source.value }], "text/plain"))
$("download-midi").addEventListener("click", () => save(output.midi, "audio/midi"))
$("download-svg").addEventListener("click", () => saveSvg(shownPages()))

// The WAV files are rendered with rumpl when asked for, one at a time, in
// a worker of their own (see audio-worker.js), made at the first.
let wavWorker = null
let wavJob = null // { id, files, wavs }

function updateWavButton() {
  $("download-wav").disabled = !!wavJob || !output.midi.length
}

function endWav(status, error = false) {
  wavJob = null
  updateWavButton()
  setStatus(status, error)
}

function renderNextWav() {
  const { id, files, wavs } = wavJob
  const bytes = files[wavs.length].bytes.slice()
  wavWorker.postMessage({ type: "wav", id, midi: bytes }, [bytes.buffer])
}

$("download-wav").addEventListener("click", () => {
  if (wavJob || !output.midi.length) return
  if (!wavWorker) {
    wavWorker = new Worker(new URL("./audio-worker.js", import.meta.url), { type: "module" })
    wavWorker.onmessage = ({ data }) => {
      if (data.id !== wavJob?.id) return
      if (data.type === "error") {
        endWav(`Cannot write the WAV file: ${data.message}`, true)
        return
      }
      const { files, wavs } = wavJob
      wavs.push({ name: files[wavs.length].name.replace(/\.midi?$/, ".wav"), bytes: data.wav })
      if (wavs.length < files.length) {
        renderNextWav()
        return
      }
      // Saved together, so that LilyTub Studio asks where only once.
      wavJob = null
      updateWavButton()
      save(wavs, "audio/wav")
    }
    wavWorker.onerror = (event) => {
      event.preventDefault()
      wavWorker.terminate()
      wavWorker = null
      if (wavJob) endWav(`Cannot write the WAV file: ${event.message || "the audio worker failed to start"}`, true)
    }
  }
  wavJob = { id: nextId++, files: output.midi, wavs: [] }
  updateWavButton()
  setStatus("Rendering the WAV file…")
  renderNextWav()
})

// The PDF is engraved only when asked for: a run writes either SVG or PDF.
let pdfJob = null // { id, timer, stem, errors }

function updatePdfButton() {
  $("download-pdf").disabled = !workerReady || !!pdfJob || !output.pages.length
}

$("download-pdf").addEventListener("click", () => {
  if (!workerReady || pdfJob) return
  const id = nextId++
  const timer = setTimeout(() => {
    worker.terminate()
    if (running) {
      clearTimeout(running.timer)
      source.release(running.mark)
    }
    running = null
    pdfJob = null
    setStatus(`Stopped: the PDF took longer than ${TIMEOUT_MS / 1000} s`, true)
    startWorker()
  }, TIMEOUT_MS)
  // Like the SVG download, the PDF follows the Crop setting.
  const cropped = crop.checked
  pdfJob = { id, timer, stem: fileStem(source.value), cropped, errors: [] }
  updatePdfButton()
  setBusy("Engraving the PDF…")
  worker.postMessage({
    type: "compile",
    id,
    source: source.value,
    format: "pdf",
    crop: cropped,
    settings: currentSettings({ midi: false }),
    includes: platform.includeDirectories(),
  })
})

async function finishPdf(message) {
  clearTimeout(pdfJob.timer)
  const { stem, cropped, errors } = pdfJob
  pdfJob = null
  updatePdfButton()
  // As with the SVG pages, a PDF written despite errors is still given.
  const suffix = cropped ? ".cropped.pdf" : ".pdf"
  const pdf = message.files[`score${suffix}`]
  const firstError = errors.length ? `: ${errors[0]}` : ""
  if (!pdf) {
    setStatus(`Cannot write the PDF${firstError}`, true)
    return
  }
  const saved = await save([{ name: `${stem}${suffix}`, bytes: pdf }], "application/pdf")
  if (!saved) return
  if (message.exitCode === 0) setWritten(saved, Math.round(message.milliseconds))
  else setFileStatus("Wrote", saved.name, saved.paths, ` despite errors${firstError}`, true)
}

// ---------------------------------------------------------------------
// MIDI playback

const player = new AudioPlayer()

/** Shows whether a score is "stopped", "loading" (until the first sound,
 * while the synthesizer is downloaded) or "playing".  A click stops it
 * unless it is stopped. */
function setPlayState(state) {
  playButton.textContent = { stopped: "▶ Play", loading: "Stop", playing: "■ Stop" }[state]
  playButton.title = state === "stopped" ? "Play the MIDI output, from the selected note if one is" : "Stop playing"
  playButton.classList.toggle("loading", state === "loading")
  if (state === "loading") playButton.setAttribute("aria-busy", "true")
  else playButton.removeAttribute("aria-busy")
}

player.onStart = () => setPlayState("playing")
player.onEnded = () => setPlayState("stopped")
player.onError = (message) => {
  setPlayState("stopped")
  setStatus(`Cannot play the MIDI file: ${message}`, true)
}

playButton.addEventListener("click", () => {
  if (player.playing) {
    player.stop()
    setPlayState("stopped")
    return
  }
  const midi = output.midi[0]
  if (!midi) return
  try {
    playedTiming = writtenTiming(midiTiming(midi.bytes), output.repeatMap)
    const from = selectedMoment()
    player.play(midi.bytes, from === null || !playedTiming ? 0 : Math.max(0, playedTiming.seconds(from)))
    // Once the synthesizer is loaded, the first sound follows at once.
    setPlayState(player.loaded ? "playing" : "loading")
    if (!cursorFrame) cursorFrame = requestAnimationFrame(updateCursor)
  } catch (error) {
    setStatus(`Cannot play the MIDI file: ${error.message}`, true)
  }
})

// ---------------------------------------------------------------------
// Playback cursor: a bar across the system at the music being played.

/** The tempo map of the MIDI file being played (see midi-timing.js), in
 * the moments of the pages where it plays repeats unfolded (see
 * repeat-map.js). */
let playedTiming = null
/** Where the played score's notes and rests are on the shown pages, made
 * on first use (see `cursorLayout`): undefined until then, null where
 * the cursor cannot be shown. */
let layout
/** The cursor's `<rect>` and the system it is in, or null. */
let cursor = null
let cursorFrame = 0

/** Half the extra height of the cursor above and below the staves, in
 * staff spaces (the SVG pages' unit), and its width. */
const CURSOR_OVERHANG = 1.5
const CURSOR_WIDTH = 0.4

/** A moment as written by SVG_PATCH: "3/8", "2" or "-1/4". */
function fraction(text) {
  const [numerator, denominator = "1"] = text.split("/")
  return Number(numerator) / Number(denominator)
}

/** Whether the MIDI file played is known to be that of the first score
 * on the pages, where the `data-score="0"` grobs are: the MIDI files are
 * those of the scores with a `\midi` block, in order (or of all scores,
 * when ADD_MIDI_CODE gives each one a `\midi` block), one per block (see
 * midi-scores.js), and the pages show those with a `\layout` block, so
 * only with as many scores on the pages as scores with MIDI files. */
function playedScoreShown() {
  const scores = new Set([...pages.querySelectorAll("[data-score]")].map((element) => element.dataset.score))
  const files = output.midiScores.reduce((sum, count) => sum + count, 0)
  return files === output.midi.length && scores.size === output.midiScores.length
}

/** The moment (in whole notes) of the played score's note or rest that
 * was clicked, or the nearest to the grob clicked (as its stem), while it
 * is highlighted for the editor's selection, or else of the earliest one
 * highlighted, or null. */
function selectedMoment() {
  if (!playedScoreShown()) return null
  const links = [...pages.querySelectorAll(".source-link.selected[data-when][data-score='0']")]
  const clicked = clickedLink?.classList.contains("selected") ? clickedLink : null
  if (clicked && links.length) {
    const center = (element) => {
      const { x, y, width, height } = element.getBoundingClientRect()
      return [x + width / 2, y + height / 2]
    }
    const [cx, cy] = center(clicked)
    const distance = (link) => {
      const [x, y] = center(link)
      return Math.hypot(x - cx, y - cy)
    }
    const nearest = links.includes(clicked)
      ? clicked
      : links.reduce((best, link) => (distance(link) < distance(best) ? link : best))
    return fraction(nearest.dataset.when)
  }
  const moments = links.map((link) => fraction(link.dataset.when)).filter(Number.isFinite)
  return moments.length ? Math.min(...moments) : null
}

/** The places in the shown pages of the first score's notes and rests,
 * as `[{ when, system, x }]` by moment (in whole notes, with `system`
 * `{ svg, top, bottom, right }` in the coordinates of its page), or null
 * where the played score is not known (see `playedScoreShown`). */
function cursorLayout() {
  if (!playedScoreShown()) return null
  const box = (element) => {
    try {
      const { x, y, width, height } = element.getBBox()
      return width || height ? { left: x, right: x + width, top: y, bottom: y + height } : null
    } catch {
      return null // Not rendered.
    }
  }
  const systems = new Map()
  for (const staff of pages.querySelectorAll(".lilytub-staff[data-score='0']")) {
    const b = box(staff)
    if (!b) continue
    const system = systems.get(staff.dataset.system)
    if (!system) systems.set(staff.dataset.system, { svg: staff.ownerSVGElement, bars: [], ...b })
    else if (system.svg === staff.ownerSVGElement) {
      system.top = Math.min(system.top, b.top)
      system.bottom = Math.max(system.bottom, b.bottom)
      system.right = Math.max(system.right, b.right)
    }
  }
  // The bar lines of each system, as `{ when, x }`: of all staves, and
  // at a line break, the one ending the system in it.
  const bars = new Map()
  for (const bar of pages.querySelectorAll(".lilytub-bar[data-when][data-score='0']")) {
    const system = systems.get(bar.dataset.system)
    const b = box(bar)
    if (!system || !b || bar.ownerSVGElement !== system.svg) continue
    const key = `${bar.dataset.system} ${bar.dataset.when}`
    const known = bars.get(key)
    if (known) {
      known.left = Math.min(known.left, b.left)
      known.right = Math.max(known.right, b.right)
    } else {
      const entry = { when: fraction(bar.dataset.when), left: b.left, right: b.right }
      bars.set(key, entry)
      system.bars.push(entry)
    }
  }
  const columns = new Map()
  for (const link of pages.querySelectorAll(".source-link[data-when][data-score='0']")) {
    const system = systems.get(link.dataset.system)
    const b = box(link)
    if (!system || !b || link.ownerSVGElement !== system.svg) continue
    const column = columns.get(link.dataset.when)
    if (!column) columns.set(link.dataset.when, { when: fraction(link.dataset.when), system, ...b })
    else if (column.system === system) {
      column.left = Math.min(column.left, b.left)
      column.right = Math.max(column.right, b.right)
    }
  }
  const notes = [...columns.values()]
    .filter(({ when }) => Number.isFinite(when))
    .map(({ when, system, left, right }) => ({ when, system, x: (left + right) / 2 }))
    .sort((a, b) => a.when - b.when)
  return notes.length ? notes : null
}

/** The system and the horizontal position of the cursor at `wholes`:
 * between the note or rest last played and the next one, moving at an
 * even pace, or towards the end of the system before a line break.  Where
 * the music played jumps elsewhere at `stretchEnd`, before the next note
 * written (as at the end of a first alternative), towards the bar line
 * there, or else nowhere. */
function cursorPlace(notes, wholes, endWholes, stretchEnd = Infinity) {
  let low = 0
  let high = notes.length
  while (low < high) {
    const mid = (low + high) >> 1
    if (notes[mid].when <= wholes) low = mid + 1
    else high = mid
  }
  const note = notes[Math.max(0, low - 1)]
  const next = notes[low]
  const sameSystem = next && next.system === note.system
  let toX = sameSystem ? next.x : note.system.right
  let toWhen = next ? next.when : Math.max(endWholes, note.when)
  if (stretchEnd > note.when && stretchEnd <= toWhen + 1e-9) {
    const bar = note.system.bars.find(({ when }) => Math.abs(when - stretchEnd) < 1e-9)
    toX = bar ? (bar.left + bar.right) / 2 : note.x
    toWhen = stretchEnd
  }
  const progress = toWhen > note.when ? Math.min(1, Math.max(0, (wholes - note.when) / (toWhen - note.when))) : 0
  return { system: note.system, x: note.x + (toX - note.x) * progress }
}

function hideCursor() {
  cursor?.element.remove()
  cursor = null
}

function updateCursor() {
  cursorFrame = 0
  if (!player.playing) {
    hideCursor()
    return
  }
  cursorFrame = requestAnimationFrame(updateCursor)
  const seconds = player.position
  if (seconds === null || !playedTiming) return
  layout ??= cursorLayout()
  if (!layout) return
  const { system, x } = cursorPlace(
    layout,
    playedTiming.wholes(seconds),
    playedTiming.endWholes,
    playedTiming.stretchEnd?.(seconds),
  )
  if (!cursor?.element.isConnected) {
    const element = document.createElementNS("http://www.w3.org/2000/svg", "rect")
    element.setAttribute("class", "playback-cursor")
    element.setAttribute("width", String(CURSOR_WIDTH))
    cursor = { element, system: null }
  }
  const { element } = cursor
  element.setAttribute("x", String(x - CURSOR_WIDTH / 2))
  if (cursor.system !== system) {
    cursor.system = system
    system.svg.append(element)
    element.setAttribute("y", String(system.top - CURSOR_OVERHANG))
    element.setAttribute("height", String(system.bottom - system.top + 2 * CURSOR_OVERHANG))
    element.scrollIntoView({ behavior: "smooth", block: "nearest", inline: "nearest" })
  }
}

// ---------------------------------------------------------------------
// Preview

let zoom = settings.zoom ?? null // null: fit to width

crop.checked = settings.crop ?? true
crop.addEventListener("change", () => {
  settings.crop = crop.checked
  saveSettings()
  renderPages()
})

function setZoom(value) {
  zoom = value
  settings.zoom = value
  saveSettings()
  applyZoom()
}

$("zoom-in").addEventListener("click", () => setZoom(Math.min(4, currentZoom() * 1.25)))
$("zoom-out").addEventListener("click", () => setZoom(Math.max(0.25, currentZoom() / 1.25)))
$("zoom-fit").addEventListener("click", () => setZoom(null))
new ResizeObserver(() => zoom === null && applyZoom()).observe(pages)

/* Marks the toolbar sections that wrapped to the start of a line, which
 * show no separator before them. */
{
  const toolbar = document.querySelector(".toolbar.sections")
  const markLineStarts = () => {
    let previous = null
    for (const section of toolbar.querySelectorAll(":scope > .section")) {
      const below = previous !== null && section.offsetTop >= previous.offsetTop + previous.offsetHeight
      section.classList.toggle("line-start", below)
      previous = section
    }
  }
  const observer = new ResizeObserver(markLineStarts)
  observer.observe(toolbar)
  observer.observe(status)
}

/** The scale of the pages relative to their natural size (1 mm = 1 mm). */
function currentZoom() {
  if (zoom !== null) return zoom
  const widest = Math.max(...[...pages.querySelectorAll("svg")].map((svg) => Number(svg.dataset.width)), 0)
  if (!widest) return 1
  const available = pages.clientWidth - 36 - (pages.querySelector(".cropped") ? 32 : 0)
  return Math.min(2.5, available / mmToPx(widest))
}

function mmToPx(mm) {
  return (mm * 96) / 25.4
}

function applyZoom() {
  const scale = currentZoom()
  for (const svg of pages.querySelectorAll("svg")) {
    svg.style.width = `${mmToPx(Number(svg.dataset.width)) * scale}px`
    svg.style.height = `${mmToPx(Number(svg.dataset.height)) * scale}px`
  }
  markSelection()
}

/** The point-and-click link of a grob: `textedit://FILE:LINE:CHAR:END`,
 * with LINE 1-based and CHAR the 0-based offset in code points. */
const SOURCE_LINK = /^textedit:\/\/(.*):(\d+):(\d+):\d+$/
const sourceLinkHref = (a) => a.getAttribute("xlink:href") ?? a.getAttribute("href") ?? ""

/** The attributes that lilytub-args.js's SVG_PATCH gives links, for the
 * playback cursor. */
const CURSOR_ATTRIBUTES = ["data-when", "data-system", "data-score"]

/** Parses an SVG page and removes what could run code: the page shows
 * the output of shared, untrusted scores.  The point-and-click links
 * into the score (`output.scorePath`, which the engine typeset) become
 * `data-line` and `data-char` attributes. */
function sanitizedSvg(text) {
  const doc = new DOMParser().parseFromString(text, "image/svg+xml")
  const svg = doc.documentElement
  if (svg.nodeName !== "svg") return null
  for (const element of [...svg.querySelectorAll("*")]) {
    const name = element.localName.toLowerCase()
    const link = name === "a" && SOURCE_LINK.exec(sourceLinkHref(element))
    if (link) {
      for (const attribute of [...element.attributes]) {
        if (!CURSOR_ATTRIBUTES.includes(attribute.name)) element.removeAttribute(attribute.name)
      }
      if (decodeURIComponent(link[1]) === output.scorePath) {
        element.setAttribute("class", "source-link")
        element.dataset.line = link[2]
        element.dataset.char = link[3]
      }
      continue
    }
    if (["script", "foreignobject", "iframe", "object", "embed", "use", "animate", "set"].includes(name)) {
      element.remove()
      continue
    }
    for (const attribute of [...element.attributes]) {
      const attr = attribute.name.toLowerCase()
      if (attr.startsWith("on")) element.removeAttribute(attribute.name)
      else if (attr === "href" || attr === "xlink:href") {
        if (!/^(https?:|mailto:|#)/i.test(attribute.value.trim())) element.removeAttribute(attribute.name)
      }
    }
    if (name === "a") {
      element.setAttribute("target", "_blank")
      element.setAttribute("rel", "noopener noreferrer")
    }
  }
  return document.importNode(svg, true)
}

/** An SVG file without the point-and-click links, which point into the
 * engine's working directory, and without the groups around the
 * staves and bar lines that are there for the playback cursor. */
function withoutSourceLinks(bytes) {
  const text = new TextDecoder().decode(bytes)
  if (!text.includes("textedit://") && !text.includes("lilytub-staff") && !text.includes("lilytub-bar")) return bytes
  const doc = new DOMParser().parseFromString(text, "image/svg+xml")
  if (doc.documentElement.nodeName !== "svg") return bytes
  for (const a of [...doc.getElementsByTagNameNS("http://www.w3.org/2000/svg", "a")]) {
    if (SOURCE_LINK.test(sourceLinkHref(a))) a.replaceWith(...a.childNodes)
  }
  for (const g of [...doc.getElementsByTagNameNS("http://www.w3.org/2000/svg", "g")]) {
    if (["lilytub-staff", "lilytub-bar"].includes(g.getAttribute("class"))) g.replaceWith(...g.childNodes)
  }
  return new XMLSerializer().serializeToString(doc)
}

function saveSvg(files) {
  return save(files.map(({ name, bytes }) => ({ name, bytes: withoutSourceLinks(bytes) })), "image/svg+xml")
}

/** Selects the source of a clicked grob in the editor, which in turn
 * highlights the grob. */
pages.addEventListener("click", (event) => {
  const link = event.target.closest?.(".source-link")
  clickedLink = link
  if (link) source.select(Number(link.dataset.line), Number(link.dataset.char))
})

/** The grob last clicked in the pages, which playback starts from while
 * it is selected: of a note repeated with `\repeat unfold`, all copies
 * are selected, but one was clicked. */
let clickedLink = null

/** The editor's main selection after the cursor last moved, or null
 * after an edit: the grobs follow the cursor, not the typing. */
let selection = null
/** The edit count of the text the shown pages were engraved from. */
let renderedVersion = -1
/** The shown pages' links with the text they stand for, made on first
 * use: `[{ link, from, to }]`. */
let linkRanges = null

/** Highlights the grobs whose source is selected, or, with an empty
 * selection, at the cursor.  Not while the pages were engraved from
 * another text, where the links point to the wrong places. */
function highlightSelection() {
  for (const link of pages.querySelectorAll(".source-link.selected")) link.classList.remove("selected")
  if (!selection || sourceVersion !== renderedVersion) return
  linkRanges ??= [...pages.querySelectorAll(".source-link")]
    .map((link) => ({ link, range: source.linkRange(Number(link.dataset.line), Number(link.dataset.char)) }))
    .filter(({ range }) => range)
    .map(({ link, range }) => ({ link, ...range }))
  const { from, to } = selection
  let hits
  if (from < to) {
    hits = linkRanges.filter((r) => r.from < to && r.to > from)
  } else {
    // In a token, or else just after one (as after typing it).
    hits = linkRanges.filter((r) => r.from <= from && from < r.to)
    if (!hits.length) hits = linkRanges.filter((r) => r.to === from)
  }
  for (const { link } of hits) link.classList.add("selected")
  markSelection()
}

/** Scrolls the pages to the first highlighted grob, unless one is in
 * view already. */
function scrollToSelection() {
  const view = pages.getBoundingClientRect()
  const shown = [...pages.querySelectorAll(".source-link.selected")]
    .map((link) => ({ link, rect: link.getBoundingClientRect() }))
    .filter(({ rect }) => rect.width || rect.height) // Drawn.
  const inView = ({ rect }) =>
    rect.top >= view.top && rect.bottom <= view.bottom && rect.left >= view.left && rect.right <= view.right
  if (!shown.length || shown.some(inView)) return
  shown[0].link.scrollIntoView({ behavior: "smooth", block: "center", inline: "center" })
}

/** Marks beside each page where its highlighted grobs are, which are
 * hard to spot on a full page: a bar per stretch of the page's height
 * they cover. */
function markSelection() {
  for (const marker of pages.querySelectorAll(".selection-marker")) marker.remove()
  const spans = new Map() // page -> [[top, bottom]] in px from its top
  for (const link of pages.querySelectorAll(".source-link.selected")) {
    const { top, bottom, width, height } = link.getBoundingClientRect()
    if (!width && !height) continue // Not drawn.
    const page = link.closest(".page")
    const pageTop = page.getBoundingClientRect().top
    if (!spans.has(page)) spans.set(page, [])
    spans.get(page).push([top - pageTop, bottom - pageTop])
  }
  const PAD = 3
  for (const [page, list] of spans) {
    list.sort((a, b) => a[0] - b[0])
    const merged = []
    for (const [top, bottom] of list) {
      const last = merged.at(-1)
      if (last && top - PAD <= last[1] + PAD) last[1] = Math.max(last[1], bottom)
      else merged.push([top, bottom])
    }
    for (const [top, bottom] of merged) {
      const marker = document.createElement("div")
      marker.className = "selection-marker"
      marker.style.top = `${top - PAD}px`
      marker.style.height = `${bottom - top + 2 * PAD}px`
      page.append(marker)
    }
  }
}

function lengthInMm(value) {
  const match = /^([\d.]+)(mm|pt|px)?$/.exec(value ?? "")
  if (!match) return null
  const n = Number(match[1])
  return match[2] === "pt" ? (n * 25.4) / 72 : match[2] === "px" ? (n * 25.4) / 96 : n
}

/** The SVG files to show and download: the cropped systems or the pages. */
function shownPages() {
  return crop.checked && output.cropped.length ? output.cropped : output.pages
}

function renderPages() {
  pages.replaceChildren()
  pages.classList.remove("stale")
  renderedVersion = output.version ?? -1
  linkRanges = null
  layout = undefined
  cursor = null
  if (!output.pages.length) {
    const p = document.createElement("p")
    p.className = "placeholder"
    p.textContent = output.done ? "No pages: the score has no \\layout output." : ""
    pages.append(p)
    return
  }
  for (const { name, bytes } of shownPages()) {
    const svg = sanitizedSvg(new TextDecoder().decode(bytes))
    if (!svg) continue
    const page = document.createElement("div")
    page.className = name.endsWith(".cropped.svg") ? "page cropped" : "page"
    page.append(svg)
    const link = document.createElement("a")
    link.className = "page-download"
    link.textContent = `↓ ${name}`
    link.href = "#"
    link.addEventListener("click", (event) => {
      event.preventDefault()
      saveSvg([{ name, bytes }])
    })
    page.append(link)
    pages.append(page)

    const [, , w, h] = (svg.getAttribute("viewBox") ?? "0 0 100 100").split(/[\s,]+/).map(Number)
    svg.dataset.width = String(lengthInMm(svg.getAttribute("width")) ?? w)
    svg.dataset.height = String(lengthInMm(svg.getAttribute("height")) ?? h)
    svg.removeAttribute("width")
    svg.removeAttribute("height")
  }
  applyZoom()
  highlightSelection()
}

// ---------------------------------------------------------------------
// Visual debugging (see debug.js)

const debugMenu = $("debug")
const debugKeys = new Set((settings.debug ?? []).filter((key) => DEBUG_OPTIONS.some((o) => o.key === key)))

function updateDebugSummary() {
  const count = debugKeys.size
  debugMenu.querySelector("summary").textContent = count ? `Debug (${count})` : "Debug"
  debugMenu.classList.toggle("active", count > 0)
}

for (const { key, label, title } of DEBUG_OPTIONS) {
  const item = document.createElement("label")
  item.className = "check"
  item.title = title
  const box = document.createElement("input")
  box.type = "checkbox"
  box.checked = debugKeys.has(key)
  box.addEventListener("change", () => {
    if (box.checked) debugKeys.add(key)
    else debugKeys.delete(key)
    settings.debug = [...debugKeys]
    saveSettings()
    updateDebugSummary()
    engrave()
  })
  item.append(box, ` ${label}`)
  debugMenu.querySelector(".menu-items").append(item)
}
updateDebugSummary()

// ---------------------------------------------------------------------
// Include folders (LilyTub Studio): searched for \include files and
// music fonts, after the score's own folder

const foldersMenu = $("folders")

function updateFolders() {
  const folders = platform.includeFolders.list()
  const items = foldersMenu.querySelector(".menu-items")
  const rows = folders.map((folder) => {
    const row = document.createElement("div")
    row.className = "folder"
    const path = document.createElement("span")
    path.textContent = folder
    path.title = folder
    const remove = document.createElement("button")
    remove.textContent = "Remove"
    remove.title = `Stop searching ${folder}`
    remove.addEventListener("click", () => {
      platform.includeFolders.remove(folder)
      updateFolders()
      engrave()
    })
    row.append(path, remove)
    return row
  })
  const note = document.createElement("p")
  note.className = "note"
  note.textContent = folders.length
    ? "Searched in this order, after the score's folder, as with lilytub -I or lilypond -I."
    : "None yet. Put music fonts (NAME-20.otf, …) and files to \\include in a folder and add it here; lilypond -I and lilytub -I take the same folder."
  const add = document.createElement("button")
  add.textContent = "Add Folder…"
  add.addEventListener("click", async () => {
    if (!(await platform.includeFolders.add())) return
    updateFolders()
    engrave()
  })
  items.replaceChildren(...rows, note, add)
  foldersMenu.querySelector("summary").textContent = folders.length ? `Folders (${folders.length})` : "Folders"
  foldersMenu.classList.toggle("active", folders.length > 0)
}

if (platform.includeFolders) updateFolders()

// Closed by a click elsewhere or Escape, as menus are.  The click's path,
// as a button that removes a folder is no longer in the menu after it.
for (const menu of [debugMenu, foldersMenu]) {
  document.addEventListener("click", (event) => {
    if (!event.composedPath().includes(menu)) menu.open = false
  })
  menu.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return
    menu.open = false
    menu.querySelector("summary").focus()
  })
}

updateArticulate(source.value)
midiInSource = hasMidiBlock(source.value, source.syntaxTree() ?? undefined)
articulate.addEventListener("change", () => {
  settings.articulate = articulate.checked
  saveSettings()
  engrave()
})

// ---------------------------------------------------------------------
// Transposition (see transpose.js): of what is engraved and played, not
// of the source, and only for this session, so that a score opened later
// is not shown in another key unnoticed

/** The semitones the music is transposed by. */
let semitones = 0
const transposeDown = $("transpose-down")
const transposeUp = $("transpose-up")
const transposeReset = $("transpose-reset")

function updateTranspose() {
  const sign = semitones > 0 ? "+" : "−"
  transposeReset.textContent = semitones ? `${sign}${Math.abs(semitones)}` : "Transpose"
  transposeReset.title = semitones
    ? `Transposed ${semitones > 0 ? "up" : "down"} ${Math.abs(semitones)} semitone${Math.abs(semitones) === 1 ? "" : "s"}, from C to ${transposedKey(semitones)}; click to undo`
    : "Transpose the music engraved and played, not the source, with the buttons beside"
  transposeReset.classList.toggle("active", semitones !== 0)
  transposeDown.disabled = semitones <= -MAX_SEMITONES
  transposeUp.disabled = semitones >= MAX_SEMITONES
}

function transpose(value) {
  value = Math.max(-MAX_SEMITONES, Math.min(MAX_SEMITONES, value))
  if (value === semitones) return
  semitones = value
  updateTranspose()
  engrave()
}

transposeDown.addEventListener("click", () => transpose(semitones - 1))
transposeUp.addEventListener("click", () => transpose(semitones + 1))
transposeReset.addEventListener("click", () => transpose(0))
updateTranspose()

/** What LilyTub adds to the MIDI output of a score that is played, as
 * `lilytub play` does: tempo words are played as tempo changes, chords
 * with \arpeggio are rolled, and `Voice.midiExpression` scales note
 * velocities per voice. */
const PLAYBACK_CODE = String.raw`\include "lilytub-playback.ly"
`

/** The LilyPond code that the aids chosen, \articulate and the
 * transposition need included before the score, and with `midi`, that
 * which makes the MIDI output play tempo words, arpeggios and per-voice
 * expression, that which tells the scores of the MIDI files, that which
 * tells where repeats played unfolded are in the pages, and that which
 * gives each score a \midi block when the source has none, for the MIDI
 * files to play (the PDF download needs neither).  ADD_MIDI_CODE comes
 * after the transposition's, replacing its music handlers: bare music is
 * then transposed as a score. */
const currentSettings = ({ midi = true } = {}) =>
  (midi ? PLAYBACK_CODE + MIDI_SCORES_CODE + REPEAT_MAP_CODE : "") +
  debugSettings([...debugKeys]) +
  (articulate.checked && !articulatedInSource ? ARTICULATE_CODE : "") +
  transposeCode(semitones) +
  (midi && !midiInSource ? ADD_MIDI_CODE : "")

// ---------------------------------------------------------------------
// Log
//
// The log is shown only while it holds more than LilyPond's progress
// report ("Parsing...", "Success: …"): a clean run has nothing to say.

const PROGRESS = /^(Processing|Parsing|Interpreting|Preprocessing|Finding|Fitting|Drawing|Layout|Converting|MIDI output|Success)/

function appendLog(stream, line) {
  if (/^Changing working directory to/.test(line)) return
  const text = line.replaceAll("/work/", "")
  const div = document.createElement("div")
  div.className = "line"
  if (/\berror:/.test(text)) div.classList.add("error")
  else if (/\bwarning:/.test(text)) div.classList.add("warning")
  else if (PROGRESS.test(text)) div.classList.add("progress")
  if (div.classList.contains("progress") || !text.trim()) div.classList.add("routine")
  else log.hidden = false
  let last = 0
  for (const match of text.matchAll(/score\.ly:(\d+):(\d+)/g)) {
    div.append(text.slice(last, match.index))
    const a = document.createElement("a")
    a.textContent = match[0]
    const [lineNumber, column] = [Number(match[1]), Number(match[2])]
    a.addEventListener("click", () => goTo(lineNumber, column))
    div.append(a)
    last = match.index + match[0].length
  }
  div.append(text.slice(last))
  log.append(div)
  log.scrollTop = log.scrollHeight
}

/** A message of LilyPond about the score, as `score.ly:LINE:COLUMN:
 * error: MESSAGE`; messages about other files have no place in the editor. */
const MESSAGE = /^(?:\/work\/)?score\.ly:(\d+):(\d+): (programming error|fatal error|error|warning): (.*)$/

function parseMessage(line) {
  const match = MESSAGE.exec(line)
  if (!match) return null
  const [, lineNumber, column, kind, message] = match
  return {
    line: Number(lineNumber),
    column: Number(column),
    severity: kind === "warning" ? "warning" : "error",
    message: kind === "error" || kind === "warning" ? message : `${kind}: ${message}`,
  }
}

function setStatus(text, isError = false) {
  status.textContent = text
  status.title = text
  status.classList.toggle("error", isError)
  status.classList.remove("stats")
}

/** A button showing `label` that shows the files at `paths` in the
 * system's file manager, or null where they cannot be shown. */
function revealButton(label, paths) {
  if (!platform.revealFiles || !paths?.length) return null
  const button = document.createElement("button")
  button.type = "button"
  button.className = "file-link"
  button.textContent = label
  button.title = platform.revealFiles.label
  button.addEventListener("click", () => platform.revealFiles.show(paths))
  return button
}

/** Says that the files at `paths` were written: "`verb` `label`" and
 * `rest`, with `label` showing them in the file manager when clicked. */
function setFileStatus(verb, label, paths, rest = "", isError = false) {
  const button = revealButton(label, paths)
  if (!button) {
    setStatus(`${verb} ${label}${rest}`, isError)
    return
  }
  status.replaceChildren(`${verb} `, button, rest)
  status.title = `${verb} ${label}${rest}`
  status.classList.toggle("error", isError)
  status.classList.remove("stats")
}

/* Shows `parts` (elements) in place of `text`, which stays as the
 * tooltip and is what screen readers read. */
function setStatusParts(text, parts) {
  const sentence = document.createElement("span")
  sentence.className = "sr-only"
  sentence.textContent = text
  for (const part of parts) part.setAttribute("aria-hidden", "true")
  status.replaceChildren(sentence, ...parts)
  status.title = text
  status.classList.remove("error")
  status.classList.add("stats")
}

/* A spinner in place of `text`. */
function setBusy(text) {
  const spinner = document.createElement("span")
  spinner.className = "spinner"
  setStatusParts(text, [spinner])
}

const PAGE_ICON = '<path d="M4 1.5h5.5L12.5 4.5v10h-8.5z M9.5 1.5v3h3"/>'
const CLOCK_ICON = '<circle cx="8" cy="8" r="6.25"/><path d="M8 4.5V8l2.5 1.5"/>'

/** An icon followed by `value`. */
function stat(paths, value) {
  const part = document.createElement("span")
  part.className = "stat"
  part.innerHTML = `<svg class="icon" viewBox="0 0 16 16">${paths}</svg><span></span>`
  part.lastChild.textContent = value
  return part
}

/* The outcome of an engraving, as icons and numbers that fit where the
 * sentence would be cut short. */
function setStats(pages, ms) {
  const text = `Engraved ${pages} page${pages === 1 ? "" : "s"} in ${ms} ms`
  setStatusParts(text, [stat(PAGE_ICON, String(pages)), stat(CLOCK_ICON, `${ms} ms`)])
}

/* A written file (as `save` resolves to) and how long it took to
 * engrave. */
function setWritten({ name, paths }, ms) {
  const file = stat(PAGE_ICON, name)
  file.classList.add("file-name")
  const button = revealButton("", paths)
  if (button) {
    button.replaceChildren(file)
    button.title = `${name}: ${platform.revealFiles.label}`
  }
  setStatusParts(`Wrote ${name}; engraved in ${ms} ms`, [button ?? file, stat(CLOCK_ICON, `${ms} ms`)])
}

// ---------------------------------------------------------------------
// The worker

let worker = null
let workerReady = false
let nextId = 1
let running = null // { id, timer }
let queued = false
let autoTimer = null

function startWorker() {
  workerReady = false
  engraveButton.disabled = true
  updatePdfButton()
  worker = platform.createEngine()
  worker.onmessage = ({ data: message }) => {
    switch (message.type) {
      case "ready":
        workerReady = true
        engraveButton.disabled = false
        updatePdfButton()
        $("version").textContent = `v${message.version}`
        registerFonts(message.fonts)
        setStatus("Ready")
        engrave()
        break
      case "failed":
        setStatus(`Cannot start LilyTub: ${message.message}`, true)
        break
      case "log":
        if (running?.id === message.id) {
          appendLog(message.stream, message.line)
          const parsed = parseMessage(message.line)
          if (parsed) running.messages.push(parsed)
        }
        else if (pdfJob?.id === message.id && /error/.test(message.line)) pdfJob.errors.push(message.line)
        break
      case "result":
        if (running?.id === message.id) finish(message)
        else if (pdfJob?.id === message.id) finishPdf(message)
        break
    }
  }
  worker.onerror = (event) => {
    setStatus(`LilyTub crashed: ${event.message ?? "unknown error"}`, true)
  }
}

let fontsRegistered = false

function registerFonts(fonts) {
  if (fontsRegistered) return
  fontsRegistered = true
  for (const { family, weight, style, data } of fonts) {
    const face = new FontFace(family, data, { weight, style })
    document.fonts.add(face)
    face.load().catch(() => {})
  }
}

function scheduleEngrave() {
  clearTimeout(autoTimer)
  autoTimer = setTimeout(engrave, AUTO_DELAY_MS)
}

function engrave() {
  clearTimeout(autoTimer)
  if (!workerReady) return
  if (running) {
    queued = true
    return
  }
  const id = nextId++
  const timer = setTimeout(() => {
    worker.terminate()
    source.release(running.mark)
    running = null
    if (pdfJob) {
      clearTimeout(pdfJob.timer)
      pdfJob = null
    }
    appendLog("stderr", `fatal error: no result after ${TIMEOUT_MS / 1000} s; stopped`)
    setStatus("Stopped: the score took too long", true)
    startWorker()
  }, TIMEOUT_MS)
  running = { id, timer, stem: fileStem(source.value), version: sourceVersion, mark: source.mark(), messages: [] }
  log.replaceChildren()
  pages.classList.add("stale")
  setBusy("Engraving…")
  worker.postMessage({
    type: "compile",
    id,
    source: source.value,
    settings: currentSettings(),
    includes: platform.includeDirectories(),
  })
}

/** Orders score.midi, score-1.midi, score-2.midi, …, score-10.midi:
 * without their extensions, as "." would come after "-". */
const byNumber = (a, b) => {
  const stem = ({ name }) => name.replace(/\.[^.]*$/, "")
  return stem(a).localeCompare(stem(b), undefined, { numeric: true })
}

function finish(message) {
  clearTimeout(running.timer)
  const { stem, version, mark, messages } = running
  running = null
  source.showDiagnostics(mark, messages)
  // LilyTub writes score.svg, score-2.midi, …; downloads use the title.
  const { [MIDI_SCORES_FILE]: scoresFile, [REPEAT_MAP_FILE]: repeatsFile, ...written } = message.files
  const files = Object.entries(written).map(([name, bytes]) => ({ name: name.replace(/^score/, stem), bytes }))
  output = {
    pages: files.filter((f) => f.name.endsWith(".svg") && !f.name.endsWith(".cropped.svg")).sort(byNumber),
    cropped: files.filter((f) => f.name.endsWith(".cropped.svg")).sort(byNumber),
    midi: files.filter((f) => /\.midi?$/.test(f.name)).sort(byNumber),
    midiScores: midiScores(scoresFile),
    repeatMap: repeatMap(repeatsFile),
    scorePath: message.scorePath,
    done: true,
    version,
  }
  const ms = Math.round(message.milliseconds)
  const errors = log.querySelectorAll(".line.error").length
  log.hidden = !log.querySelector(".line:not(.routine)")
  if (message.exitCode === 0) {
    setStats(output.pages.length, ms)
  } else {
    const count = errors ? ` (${errors} error${errors === 1 ? "" : "s"})` : ""
    setStatus(`Failed${count} after ${ms} ms`, true)
  }
  log.querySelector(".line.error")?.scrollIntoView({ block: "nearest" })
  if (output.pages.length || message.exitCode === 0) renderPages()
  $("download-svg").disabled = !output.pages.length
  updatePdfButton()
  $("download-midi").disabled = !output.midi.length
  updateWavButton()
  playButton.disabled = !output.midi.length
  if (player.playing) {
    player.stop()
    setPlayState("stopped")
  }
  if (queued) {
    queued = false
    engrave()
  }
}

engraveButton.addEventListener("click", engrave)

auto.checked = settings.auto ?? true
auto.addEventListener("change", () => {
  settings.auto = auto.checked
  saveSettings()
})

// ---------------------------------------------------------------------
// Resizing the panes

const split = $("split")
const divider = $("divider")
if (settings.split) split.style.setProperty("--split", settings.split)

divider.addEventListener("pointerdown", (event) => {
  divider.setPointerCapture(event.pointerId)
  divider.classList.add("dragging")
  const move = (e) => {
    const rect = split.getBoundingClientRect()
    const percent = Math.min(80, Math.max(20, ((e.clientX - rect.left) / rect.width) * 100))
    settings.split = `${percent.toFixed(1)}%`
    split.style.setProperty("--split", settings.split)
  }
  const up = () => {
    divider.classList.remove("dragging")
    divider.removeEventListener("pointermove", move)
    divider.removeEventListener("pointerup", up)
    saveSettings()
  }
  divider.addEventListener("pointermove", move)
  divider.addEventListener("pointerup", up)
})

divider.addEventListener("keydown", (event) => {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return
  const current = parseFloat(getComputedStyle(split).getPropertyValue("--split")) || 45
  const percent = Math.min(80, Math.max(20, current + (event.key === "ArrowLeft" ? -2 : 2)))
  settings.split = `${percent}%`
  split.style.setProperty("--split", settings.split)
  saveSettings()
})

// ---------------------------------------------------------------------
// Start

const initial = await platform.init({
  get value() {
    return source.value
  },
  set value(text) {
    setSource(text)
  },
  /** Replaces the text, keeping the selection where it can. */
  reload: (text) => source.reload(text),
  engrave: () => engrave(),
  /** The stem of the names of the files written from the score. */
  stem: () => fileStem(source.value),
  setStatus,
  setFileStatus: (verb, name, paths) => setFileStatus(verb, name, paths),
})
setSource(initial ?? (await sourceFromHash()) ?? localStorage.getItem(`${STORAGE_KEY}:source`) ?? examples[0].source)
startWorker()
