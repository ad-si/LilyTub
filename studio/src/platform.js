// LilyTub Studio's side of the page (see playground/src/platform.js,
// whose exports these are): scores typeset by the native lilytub, files
// opened and saved with the system's dialogs, and the score kept in a
// file, whose name the window's title shows and which is reloaded when
// another program changes it.

import { invoke } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"
import { NativeEngine } from "./engine.js"

export const STUDIO = true

export const STORAGE_KEY = "lilytub-studio"

export const shareBase = () => "https://ad-si.github.io/LilyTub/"

export const createEngine = () => new NativeEngine()

const NEW_SCORE = `\\version "2.26.0"\n\n{\n  c'4\n}\n`

/** The editor, as given to `init`. */
let editor = null
/** The file the score is kept in, as `{ path, name, directory }`, or null
 * while it is in none. */
let file = null
/** The text last read from or written to the file (or "" while there is
 * none), or null where the file could not be read. */
let savedText = ""
/** The title last given to the window. */
let shownTitle = null

const edited = () => editor.value !== savedText

/** Makes `place` (`{ path, name, directory }`, or null) the score's file,
 * and watches it for changes made by other programs. */
function setFile(place) {
  if (place?.path !== file?.path) {
    invoke("watch_file", { path: place?.path ?? null }).catch((error) =>
      editor.setStatus(`Cannot watch ${place.name} for changes: ${error}`, true),
    )
  }
  file = place
}

/** Puts the file at `path` first in the File menu's Open Recent. */
const addRecent = (path) => invoke("add_recent_file", { path }).catch(() => {})

/** The name of a file without its extension. */
const stemOf = (name) => name.replace(/\.[^.]*$/, "")

/** Writes `bytes` (a Uint8Array or a string) to the file `name` in
 * `directory`; resolves to the file's path. */
function writeFile(directory, name, bytes) {
  const body = typeof bytes === "string" ? new TextEncoder().encode(bytes) : bytes
  return invoke("write_file", body, {
    headers: { directory: encodeURIComponent(directory), name: encodeURIComponent(name) },
  })
}

/** Asks where to save a file named `name` by default, and returns the
 * place as `{ path, name, directory }`, or null. */
function askWhere(name) {
  return invoke("pick_save_path", { name, directory: file?.directory ?? null })
}

/** Saves `files`, of which the dialog asks where to put the first.  The
 * others go beside it, named after it as LilyPond names them after the
 * first: with "Song.svg" saved as "Final.svg", "Song-2.svg" becomes
 * "Final-2.svg". */
export async function saveFiles(files) {
  if (!files.length) return null
  const place = await askWhere(files[0].name)
  if (!place) return null
  const from = stemOf(files[0].name)
  const to = stemOf(place.name)
  const paths = []
  for (const [index, { name, bytes }] of files.entries()) {
    const target = index === 0 ? place.name : name.startsWith(from) ? to + name.slice(from.length) : name
    paths.push(await writeFile(place.directory, target, bytes))
  }
  return { name: place.name, paths }
}

const FILE_MANAGER = /Mac/.test(navigator.platform)
  ? "Finder"
  : /Win/.test(navigator.platform)
    ? "Explorer"
    : "the file manager"

export const revealFiles = {
  label: `Show in ${FILE_MANAGER}`,
  /** Shows the files at `paths`, all in one folder, selected in the
   * system's file manager. */
  show(paths) {
    invoke("reveal_files", { paths }).catch((error) => editor.setStatus(`Cannot show ${paths[0]}: ${error}`, true))
  },
}

export const outputStem = (fromTitle) => (file ? stemOf(file.name) : fromTitle)

const FOLDERS_KEY = `${STORAGE_KEY}:include-folders`

/** The folders chosen in the Folders menu, searched after the score's
 * own (as with `lilytub -I`): a place for music fonts and `\include`d
 * files kept apart from any LilyTub or LilyPond version.  The engine's
 * process also searches those in $LILYTUB_INCLUDE, after these. */
let folders = JSON.parse(localStorage.getItem(FOLDERS_KEY) ?? "[]")

export const includeFolders = {
  list: () => [...folders],
  /** Asks for a folder and adds it; returns whether the list changed. */
  async add() {
    const folder = await invoke("pick_folder")
    if (!folder || folders.includes(folder)) return false
    folders = [...folders, folder]
    localStorage.setItem(FOLDERS_KEY, JSON.stringify(folders))
    return true
  },
  remove(folder) {
    folders = folders.filter((f) => f !== folder)
    localStorage.setItem(FOLDERS_KEY, JSON.stringify(folders))
  },
}

export const includeDirectories = () => [...(file ? [file.directory] : []), ...folders]

/** Shows the file's name in the window's title, marked while the score
 * has changes not saved, and keeps where the file is for the next start
 * (the page keeps the text). */
function update() {
  const isEdited = edited()
  const title = `${isEdited ? "• " : ""}${file?.name ?? "Untitled"} — LilyTub Studio`
  if (title !== shownTitle) {
    shownTitle = title
    invoke("set_document", { title, edited: isEdited }).catch(() => {})
  }
  localStorage.setItem(`${STORAGE_KEY}:file`, JSON.stringify(file))
}

export function sourceChanged() {
  if (editor) update()
}

export function sourceReplaced() {
  setFile(null)
  savedText = ""
}

/** Reads the file at `path` and makes it the score's file; returns its
 * text, or null (and says why) where it cannot be read. */
async function load(path) {
  try {
    const document = await invoke("read_document", { path })
    setFile({ path: document.path, name: document.name, directory: document.directory })
    savedText = document.text
    addRecent(document.path)
    return document.text
  } catch (error) {
    editor.setStatus(`Cannot open ${path}: ${error}`, true)
    return null
  }
}

/** Saves the score to its file, or with `as`, or while it has none, to
 * the file the dialog asks for.  Returns whether it was saved. */
async function save({ as = false } = {}) {
  const place = !file || as ? await askWhere(`${editor.stem()}.ly`) : file
  if (!place) return false
  const text = editor.value
  let path
  try {
    path = await writeFile(place.directory, place.name, text)
  } catch (error) {
    editor.setStatus(`Cannot save ${place.name}: ${error}`, true)
    return false
  }
  const moved = place.directory !== file?.directory
  setFile(place)
  savedText = text
  update()
  addRecent(path)
  editor.setFileStatus("Saved", place.name, [path])
  // The `\include`d files are now looked for elsewhere.
  if (moved) editor.engrave()
  return true
}

export async function confirmReplace() {
  if (!edited()) return true
  const answer = await invoke("confirm_unsaved", { name: file?.name ?? "Untitled" })
  if (answer === "save") return save()
  return answer === "discard"
}

export async function openDocument() {
  if (!(await confirmReplace())) return null
  const path = await invoke("pick_open_path", { directory: file?.directory ?? null })
  return path ? load(path) : null
}

/** Opens the file at `path` in place of the score, as for files opened
 * from the system's file manager while the app runs. */
async function openPath(path) {
  if (!(await confirmReplace())) return
  const text = await load(path)
  if (text === null) return
  editor.value = text
  editor.engrave()
}

async function newScore() {
  if (!(await confirmReplace())) return
  sourceReplaced()
  editor.value = NEW_SCORE
  editor.engrave()
}

/** Whether the file is being compared with the score (see `fileChanged`),
 * and whether it changed again meanwhile. */
let checking = false
let changedAgain = false

/** Takes in the file's text after another program changed it: replaces
 * the score with it, but asks first where that would lose changes not
 * saved. */
async function fileChanged() {
  if (checking) {
    changedAgain = true
    return
  }
  checking = true
  try {
    do {
      changedAgain = false
      // Some editors write in steps; the last of them is the one to read.
      await new Promise((resolve) => setTimeout(resolve, 100))
      if (!changedAgain) await takeInFile()
    } while (changedAgain)
  } finally {
    checking = false
  }
}

async function takeInFile() {
  if (!file) return
  const { path, name } = file
  let text
  try {
    text = (await invoke("read_document", { path })).text
  } catch {
    // Gone, or being replaced: the score keeps its text.
    return
  }
  if (file?.path !== path || text === savedText) return
  // Equal where the app saved the score itself.
  const reload = text !== editor.value && (!edited() || (await invoke("confirm_reload", { name })))
  // Another file opened while the dialog was open.
  if (file?.path !== path) return
  // Where the score is kept, it is now the one changed from what the
  // file holds.
  savedText = text
  if (reload && text !== editor.value) {
    editor.reload(text)
    editor.engrave()
    editor.setStatus(`Reloaded ${name}`)
  }
  update()
}

/** Opens links to web pages (the header's, and those in scores) in the
 * browser, as the app's window shows only the app. */
function openLinksInBrowser() {
  document.addEventListener("click", (event) => {
    const link = event.target.closest?.("a")
    const href = link?.getAttribute("href") ?? link?.getAttribute("xlink:href")
    if (!href || !/^(https?:|mailto:)/i.test(href)) return
    event.preventDefault()
    invoke("open_url", { url: href }).catch((error) => editor.setStatus(`Cannot open ${href}: ${error}`, true))
  })
}

export async function init(api) {
  editor = api
  document.getElementById("new").addEventListener("click", newScore)
  document.getElementById("save").addEventListener("click", () => save())
  openLinksInBrowser()
  const actions = {
    new: newScore,
    open: () => document.getElementById("open").click(),
    save: () => save(),
    "save-as": () => save({ as: true }),
  }
  await listen("menu", ({ payload }) => actions[payload]?.())
  await listen("open-paths", ({ payload: [path] }) => path && openPath(path))
  await listen("tauri://drag-drop", ({ payload: { paths: [path] } }) => path && openPath(path))
  await listen("file-changed", fileChanged)
  await listen("close-requested", async () => {
    if (await confirmReplace()) invoke("close_window")
  })

  // A file given on the command line, or opened from the file manager.
  const [path] = await invoke("take_opened_paths")
  const text = path ? await load(path) : null
  if (text !== null) return text
  // Else the score as it was left, with its file, if any.
  setFile(JSON.parse(localStorage.getItem(`${STORAGE_KEY}:file`) ?? "null"))
  if (file) {
    try {
      savedText = (await invoke("read_document", { path: file.path })).text
    } catch {
      savedText = null // Gone: the text is kept, as not saved.
    }
  }
  return null
}
