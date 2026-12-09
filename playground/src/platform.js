// What the page does differently in the browser and in LilyTub Studio,
// the desktop app: studio/build.mjs bundles studio/src/platform.js in
// place of this module, which has the same exports.

/** Whether this is LilyTub Studio. */
export const STUDIO = false

/** The prefix of the keys the page keeps its state under in localStorage. */
export const STORAGE_KEY = "lilytub-playground"

/** The page that share links open. */
export const shareBase = () => location.href

/** Starts the engine that typesets the scores: an object with the
 * interface of a Worker running worker.js, which documents its messages. */
export const createEngine = () => new Worker(new URL("./worker.js", import.meta.url), { type: "module" })

/** Downloads `files` (`[{ name, bytes }]`, `bytes` a Uint8Array or a
 * string), all of the MIME type `type`.  Returns `{ name, paths }`, the
 * name the first file was written as and the paths of the files where
 * known (none here), or null where nothing was written. */
export async function saveFiles(files, type) {
  for (const { name, bytes } of files) {
    const url = URL.createObjectURL(new Blob([bytes], { type }))
    const a = document.createElement("a")
    a.href = url
    a.download = name
    a.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
  }
  return files.length ? { name: files[0].name, paths: [] } : null
}

/** Shows written files in the system's file manager, as `{ label,
 * show(paths) }`, or null where files cannot be shown. */
export const revealFiles = null

/** The stem of the names of the files written from the score, given the
 * one taken from its title. */
export const outputStem = (fromTitle) => fromTitle

/** Directories to search for `\include`d files and music fonts. */
export const includeDirectories = () => []

/** The folders the user added to `includeDirectories`, as
 * `{ list(), add(), remove(folder) }` (`add` asks for one and resolves
 * to whether the list changed), or null where there are none to add. */
export const includeFolders = null

/** Sets up what the platform adds to the page, given the editor
 * (`{ value, reload(text), engrave(), stem(), setStatus(text, isError),
 * setFileStatus(verb, name, paths) }`), and returns
 * the source to start with, or null for the one the page kept. */
export async function init() {
  return null
}

/** Asks whether the source may be replaced by another (an example or an
 * opened file): always, as the browser keeps no files. */
export async function confirmReplace() {
  return true
}

/** Called when the source was replaced by `text`, which is in no file. */
export function sourceReplaced() {}

/** Called after each edit of the source. */
export function sourceChanged() {}

/** Opens a file and returns its text, or null; undefined where the page
 * opens files itself (with a file input). */
export const openDocument = undefined
