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

export class LilyTub {
  /** `module` is the compiled lilytub.wasm, `dataFiles` the unpacked
   * data bundle. */
  constructor(module, dataFiles) {
    this.module = module
    this.dataFiles = dataFiles
  }

  /** Typesets `source` and returns the exit code, the log and the files
   * written: SVG pages and MIDI files, or with `format: "pdf"` a PDF file
   * (and the MIDI files), with `crop: true` also score.cropped.pdf.
   * Every run gets a fresh instance: the interpreter's heap is never
   * freed during a run. */
  async compile(source, { onLog, format = "svg", crop = false } = {}) {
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
    const pending = { stdout: "", stderr: "" }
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
    const formatArgs = {
      // Also writes score.cropped.svg: all systems, without the page.
      svg: ["--svg", "-dcrop"],
      // Written by the krilla backend.  Point-and-click links would point
      // into the in-memory file system.  -dcrop would select the PS
      // backend (for its cropped PNG), which needs Ghostscript, so the
      // backend is given explicitly.
      pdf: crop ? ["--pdf", "-dbackend=krilla", "-dcrop"] : ["--pdf"],
    }[format]
    if (!formatArgs) throw new Error(`unknown output format: ${format}`)
    const args = [
      "lilytub",
      ...formatArgs,
      "-dno-point-and-click",
      "-o",
      "/work/score",
      "/work/score.ly",
    ]
    const env = ["LILYTUB_DATADIR=/data", "HOME=/work"]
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
    let exitCode
    try {
      exitCode = wasi.start(instance)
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
    for (const stream of ["stdout", "stderr"]) {
      if (pending[stream]) emit(stream, pending[stream])
    }
    const files = collectFiles(work.dir)
    files.delete("score.ly")
    return { exitCode, log, files }
  }
}
