// Runs the lilytub binary (built for wasm32-wasip1) on an in-memory file
// system.  Shared by the playground's worker and the Node smoke test.

import {
  WASI,
  File,
  Directory,
  OpenFile,
  ConsoleStdout,
  PreopenDirectory,
  WASIProcExit,
} from "@bjorn3/browser_wasi_shim"

/** Decodes the data bundle written by build.mjs: a little-endian u32
 * giving the length of a JSON list of [path, size] pairs, the list, then
 * the files' contents one after another. */
export function unpackData(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const headerLength = view.getUint32(0, true)
  const header = JSON.parse(
    new TextDecoder().decode(bytes.subarray(4, 4 + headerLength)),
  )
  const files = new Map()
  let offset = 4 + headerLength
  for (const [path, size] of header) {
    files.set(path, bytes.subarray(offset, offset + size))
    offset += size
  }
  return files
}

/** Builds a read-only directory tree from a map of relative paths to
 * contents. */
function directoryTree(files) {
  const root = new Map()
  for (const [path, data] of files) {
    const parts = path.split("/")
    let dir = root
    for (const part of parts.slice(0, -1)) {
      if (!dir.has(part)) dir.set(part, new Map())
      dir = dir.get(part)
    }
    dir.set(parts.at(-1), data)
  }
  const build = (entries) =>
    new Map(
      [...entries].map(([name, value]) => [
        name,
        value instanceof Map
          ? new Directory(build(value))
          : new File(value, { readonly: true }),
      ]),
    )
  return build(root)
}

/** Collects the regular files of an in-memory directory, recursively. */
function collectFiles(dir, prefix = "", out = new Map()) {
  for (const [name, inode] of dir.contents) {
    if (inode instanceof Directory) collectFiles(inode, `${prefix}${name}/`, out)
    else if (inode instanceof File) out.set(prefix + name, inode.data)
  }
  return out
}

/** Gives the grobs that a grob caused (stems, flags, dots of a note
 * head, …) the point-and-click link of that grob.  Upstream links only
 * the grobs an event caused, so that selecting a note would highlight
 * its head but not its stem.  Patches the SVG backend's `grob-cause`,
 * which output-svg.scm puts in its dispatch list when it is loaded. */
const LINK_CAUSED_GROBS = `(let* ((m (resolve-module '(lily output-svg)))
       (link (module-ref m 'grob-cause)))
  (define (source-grob grob)
    (let ((cause (ly:grob-property grob 'cause)))
      (if (ly:grob? cause) (source-grob cause) grob)))
  (set-cdr! (assq 'grob-cause (module-ref m 'stencil-dispatch-alist))
            (lambda (offset grob) (link offset (source-grob grob)))))`

/** The arguments for each output format.  The score is always
 * /work/score.ly, so the arguments of a format never change, which is
 * what lets one start-up snapshot serve every run with that format. */
function formatArgs(format, crop) {
  const args = {
    // Also writes score.cropped.svg: all systems, without the page.  The
    // point-and-click links (textedit:///work/score.ly:line:char:column)
    // let the page select a grob's source when it is clicked.
    svg: ["--svg", "-dcrop", "-e", LINK_CAUSED_GROBS],
    // Written by the krilla backend.  Point-and-click links would point
    // into the in-memory file system.  -dcrop would select the PS
    // backend (for its cropped PNG), which needs Ghostscript, so the
    // backend is given explicitly.
    pdf: [...(crop ? ["--pdf", "-dbackend=krilla", "-dcrop"] : ["--pdf"]), "-dno-point-and-click"],
  }[format]
  if (!args) throw new Error(`unknown output format: ${format}`)
  return ["lilytub", ...args, "-o", "/work/score", "/work/score.ly"]
}

export class LilyTub {
  /** `module` is the compiled lilytub.wasm, `dataFiles` the unpacked
   * data bundle.  With `snapshot: false`, every run starts LilyTub from
   * scratch. */
  constructor(module, dataFiles, { snapshot = true } = {}) {
    this.module = module
    this.dataFiles = dataFiles
    this.useSnapshots =
      snapshot && WebAssembly.Module.exports(module).some(({ name }) => name === "lilytub_resume")
    /** Start-up snapshots by argument list: promises of
     * `{ memory, log, pending }`, or of null where none could be made. */
    this.snapshots = new Map()
  }

  /** Typesets `source` and returns the exit code, the log and the files
   * written: SVG pages and MIDI files, or with `format: "pdf"` a PDF file
   * (and the MIDI files), with `crop: true` also score.cropped.pdf.
   *
   * Every run gets a fresh instance: the interpreter's heap is never
   * freed during a run.  Starting up (loading LilyPond's Scheme runtime)
   * takes most of the time of a short score, so it is done once per
   * format: `lilytub --lilytub-snapshot` starts up and exits just before
   * typesetting, its memory is kept, and each run starts a fresh
   * instance on a copy of it, where LilyTub goes on typesetting (see
   * `cli::resume`). */
  async compile(source, { onLog, format = "svg", crop = false } = {}) {
    const args = formatArgs(format, crop)
    const snapshot = this.useSnapshots ? await this.snapshot(args) : null
    const log = []
    const emit = (stream, line) => {
      // With -dcrop, upstream adds PNG to the formats of the cropped file
      // and then warns that the SVG backend cannot write it.
      if (line === "warning: ignoring unsupported formats (png)") return
      // The same for the krilla backend.
      if (crop && line.startsWith("warning: the krilla backend only writes PDF;")) return
      log.push({ stream, line })
      onLog?.(stream, line)
    }
    // What the start-up printed, as if this run had printed it.
    for (const { stream, line } of snapshot?.log ?? []) emit(stream, line)
    const { exitCode, work } = await this.run(args, source, emit, snapshot)
    const files = collectFiles(work.dir)
    files.delete("score.ly")
    return { exitCode, log, files }
  }

  /** Gets a format ready ahead of its first run, so that the first run
   * takes about as long as the later ones: makes the start-up snapshot,
   * then typesets a note, which has the browser optimize the code that
   * typesetting runs (the first score would otherwise take twice as long). */
  async prepare({ format = "svg", crop = false } = {}) {
    if (this.useSnapshots) await this.snapshot(formatArgs(format, crop))
    await this.compile(`\\version "2.26.0"\n{ c'4 }\n`, { format, crop })
  }

  /** The start-up snapshot for `args`, made on first use: the memory
   * and what the start-up printed, the complete lines and the rest. */
  snapshot(args) {
    const key = JSON.stringify(args)
    if (!this.snapshots.has(key)) {
      this.snapshots.set(
        key,
        (async () => {
          const log = []
          const run = await this.run(
            [args[0], "--lilytub-snapshot", ...args.slice(1)],
            "",
            (stream, line) => log.push({ stream, line }),
            null,
          )
          // Without a snapshot, runs start from scratch.
          if (run.exitCode !== 0) return null
          const memory = await this.memoryChanges(new Uint8Array(run.memory.buffer))
          return { memory, log, pending: run.pending }
        })(),
      )
    }
    return this.snapshots.get(key)
  }

  /** What a fresh instance needs to have `memory`: its size, and the
   * ranges where it differs from the memory of a new instance (mostly the
   * heap: the 64 MB stack, for one, is nearly all zeros), so that a
   * resumed run copies about a quarter of it. */
  async memoryChanges(memory) {
    const fresh = await WebAssembly.instantiate(this.module, {
      wasi_snapshot_preview1: new WASI([], [], []).wasiImport,
    })
    const initial = new Uint8Array(fresh.exports.memory.buffer)
    // Compared in 64 KiB chunks, 8 bytes at a time.
    const chunk = 65536
    const words = new BigUint64Array(memory.buffer, memory.byteOffset, memory.byteLength / 8)
    const initialWords = new BigUint64Array(initial.buffer, 0, initial.byteLength / 8)
    const differs = (start) => {
      for (let i = start / 8; i < (start + chunk) / 8; i++) {
        if (words[i] !== (initialWords[i] ?? 0n)) return true
      }
      return false
    }
    const ranges = []
    for (let start = 0; start < memory.byteLength; start += chunk) {
      if (!differs(start)) continue
      const last = ranges.at(-1)
      if (last && last.end === start) last.end += chunk
      else ranges.push({ start, end: start + chunk })
    }
    return {
      size: memory.byteLength,
      ranges: ranges.map(({ start, end }) => ({ start, bytes: memory.slice(start, end) })),
    }
  }

  /** Runs lilytub with `args` on a fresh instance, or resumes the run
   * that left `snapshot`, and returns the exit code, the instance's
   * memory, the /work directory and, for a snapshot run, the text after
   * the last newline of each stream, which the resumed run continues. */
  async run(args, source, emit, snapshot) {
    const pending = { stdout: "", stderr: "", ...snapshot?.pending }
    const output = (stream) => {
      const decoder = new TextDecoder()
      return new ConsoleStdout((bytes) => {
        const lines = (pending[stream] + decoder.decode(bytes, { stream: true })).split("\n")
        pending[stream] = lines.pop()
        for (const line of lines) emit(stream, line)
      })
    }
    const work = new PreopenDirectory(
      "/work",
      new Map([["score.ly", new File(new TextEncoder().encode(source))]]),
    )
    // The data tree is rebuilt per run, since directories keep a link
    // to their parent.
    const data = new PreopenDirectory("/data", directoryTree(this.dataFiles))
    const env = ["LILYTUB_DATADIR=/data", "HOME=/work"]
    // A resumed run must get the same file descriptors as the snapshot:
    // the C library keeps its table of preopened directories in memory.
    const fds = [
      new OpenFile(new File([])),
      output("stdout"),
      output("stderr"),
      data,
      work,
    ]
    // Without `debug: false` the shim logs every call.
    const wasi = new WASI(args, env, fds, { debug: false })
    const instance = await WebAssembly.instantiate(this.module, {
      wasi_snapshot_preview1: wasi.wasiImport,
    })
    const instanceMemory = instance.exports.memory
    let exitCode
    try {
      if (snapshot) {
        const { size, ranges } = snapshot.memory
        const missing = size - instanceMemory.buffer.byteLength
        if (missing > 0) instanceMemory.grow(missing / 65536)
        const target = new Uint8Array(instanceMemory.buffer)
        for (const { start, bytes } of ranges) target.set(bytes, start)
        wasi.inst = instance
        exitCode = instance.exports.lilytub_resume()
      } else {
        exitCode = wasi.start(instance)
      }
    } catch (error) {
      if (error instanceof WASIProcExit) {
        exitCode = error.code
      } else {
        const message =
          error instanceof RangeError
            ? `${error.message}: the score's Scheme code recursed too deeply for the browser's stack`
            : `${error}`
        for (const stream of ["stdout", "stderr"]) {
          if (pending[stream]) emit(stream, pending[stream])
          pending[stream] = ""
        }
        emit("stderr", `fatal error: ${message}`)
        exitCode = 134
      }
    }
    const snapshotRun = args[1] === "--lilytub-snapshot"
    if (!snapshotRun) {
      for (const stream of ["stdout", "stderr"]) {
        if (pending[stream]) emit(stream, pending[stream])
      }
    }
    return { exitCode, memory: instanceMemory, work, pending }
  }
}
