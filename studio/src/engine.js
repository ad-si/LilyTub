// Typesets scores with the native lilytub, which the app runs as a
// process of its own for each score (see src-tauri/src/engine.rs).  It
// has the interface of the playground's worker (playground/src/worker.js
// documents the messages), so that the page drives both alike.

import { Channel, invoke } from "@tauri-apps/api/core"
import { textFont } from "../../playground/src/fonts.js"
import { formatArgs, ignoredLogLine } from "../../playground/src/lilytub-args.js"

/** The files of a run, in a directory of its own, which is the
 * working directory of lilytub: the messages then name the score
 * `score.ly`, as the page expects. */
const PATHS = { score: "score.ly", settings: "settings.ly", output: "score" }

/** Decodes what the `compile` command returns: a little-endian u32 giving
 * the length of a JSON header `{ exitCode, scorePath, files }`, with
 * `files` a list of [name, size] pairs, the header, then the files'
 * contents one after another. */
function unpack(buffer) {
  const bytes = new Uint8Array(buffer)
  const headerLength = new DataView(buffer).getUint32(0, true)
  const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + headerLength)))
  const files = {}
  let offset = 4 + headerLength
  for (const [name, size] of header.files) {
    files[name] = bytes.slice(offset, offset + size)
    offset += size
  }
  return { ...header, files }
}

export class NativeEngine {
  constructor() {
    this.onmessage = null
    this.onerror = null
    /** The ids of the runs not finished. */
    this.running = new Set()
    this.terminated = false
    this.ready = this.#start()
  }

  #post(data) {
    if (!this.terminated) this.onmessage?.({ data })
  }

  async #start() {
    try {
      const { version, fonts: paths } = await invoke("engine_info")
      const fonts = []
      for (const path of paths) {
        const font = textFont(path)
        if (font) fonts.push({ ...font, data: await invoke("font", { path }) })
      }
      this.#post({ type: "ready", version, fonts })
    } catch (error) {
      this.#post({ type: "failed", message: String(error) })
      throw error
    }
  }

  postMessage(message) {
    if (message.type === "compile") this.#compile(message)
  }

  async #compile({ id, source, format = "svg", crop = false, settings = "", includes = [] }) {
    try {
      await this.ready
    } catch {
      return // Reported as failed.
    }
    const started = performance.now()
    // The lines come through a channel, which ends with `{ end: true }`
    // after the last: they may arrive after the command has returned.
    let ended
    const allLogged = new Promise((resolve) => (ended = resolve))
    const onLog = new Channel()
    onLog.onmessage = ({ stream, line, end }) => {
      if (end) ended()
      else if (!ignoredLogLine(line, crop)) this.#post({ type: "log", id, stream, line })
    }
    this.running.add(id)
    let result
    try {
      const args = formatArgs(format, crop, PATHS, includes)
      const [packed] = await Promise.all([invoke("compile", { id, args, source, settings, onLog }), allLogged])
      result = unpack(packed)
    } catch (error) {
      this.#post({ type: "log", id, stream: "stderr", line: `fatal error: ${error}` })
      result = { exitCode: 1, files: {}, scorePath: null }
    } finally {
      this.running.delete(id)
    }
    this.#post({ type: "result", id, ...result, milliseconds: performance.now() - started })
  }

  /** Stops the runs, whose results are then never posted. */
  terminate() {
    this.terminated = true
    if (this.running.size) invoke("cancel", { ids: [...this.running] }).catch(() => {})
  }
}
