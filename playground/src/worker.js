// Loads lilytub.wasm and the data bundle, then typesets the scores the
// page sends.  Runs in a Web Worker so that a long run (or an endless
// loop in a score's Scheme code) never blocks the page.  LilyTub Studio
// runs the native binary instead, behind the same messages
// (studio/src/engine.js).
//
// Messages from the page:
//   { type: "compile", id, source, format, crop, settings, includes }
//                          typesets `source` (see `LilyTub.compile`);
//                          `includes`, the directories to search for
//                          `\include`d files, is for Studio only
// and to the page:
//   { type: "ready", version, fonts }     ready for the first score
//   { type: "failed", message }           cannot start
//   { type: "log", id, stream, line }     a line the run printed
//   { type: "result", id, exitCode, files, scorePath, milliseconds }

import { LilyTub, unpackData } from "./lilytub.js"
import { fetchChecked, loadManifest, loadWasm } from "./load.js"
import { textFont } from "./fonts.js"

async function loadData(url) {
  const bytes = new Uint8Array(await (await fetchChecked(url)).arrayBuffer())
  // A server may already have removed the gzip layer.
  if (bytes[0] !== 0x1f || bytes[1] !== 0x8b) return unpackData(bytes)
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"))
  return unpackData(new Uint8Array(await new Response(stream).arrayBuffer()))
}

const ready = (async () => {
  const manifest = await loadManifest()
  const [module, data] = await Promise.all([loadWasm(manifest.wasm), loadData(manifest.data)])
  const fonts = []
  for (const [path, bytes] of data) {
    const font = textFont(path)
    if (font) fonts.push({ ...font, data: bytes.slice() })
  }
  const lilytub = new LilyTub(module, data)
  // Starting up takes longer than typesetting a short score; done here,
  // it is not counted in the time the page shows for the first score.
  await lilytub.prepare()
  postMessage({ type: "ready", version: manifest.version, fonts })
  return lilytub
})()

ready.catch((error) => postMessage({ type: "failed", message: String(error) }))

onmessage = async ({ data: message }) => {
  if (message.type !== "compile") return
  const lilytub = await ready
  const started = performance.now()
  const result = await lilytub.compile(message.source, {
    format: message.format,
    crop: message.crop,
    settings: message.settings,
    onLog: (stream, line) => postMessage({ type: "log", id: message.id, stream, line }),
  })
  // Copies, so that each file has a buffer of its own to transfer.
  const files = Object.fromEntries([...result.files].map(([name, bytes]) => [name, bytes.slice()]))
  postMessage(
    {
      type: "result",
      id: message.id,
      exitCode: result.exitCode,
      files,
      scorePath: result.scorePath,
      milliseconds: performance.now() - started,
    },
    Object.values(files).map((bytes) => bytes.buffer),
  )
}
