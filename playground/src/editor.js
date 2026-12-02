// The source editor: CodeMirror with codemirror-lang-lilypond, which
// gives highlighting, folding, indentation and command completion.

import { basicSetup } from "codemirror"
import { EditorView, keymap } from "@codemirror/view"
import { Compartment, EditorState, Prec } from "@codemirror/state"
import { indentWithTab } from "@codemirror/commands"
import { indentUnit, syntaxHighlighting } from "@codemirror/language"
import { oneDarkHighlightStyle } from "@codemirror/theme-one-dark"
import { lilypond } from "codemirror-lang-lilypond"

// basicSetup's default highlight style is made for light backgrounds;
// in dark mode, CodeMirror's One Dark style takes over.
const darkMode = matchMedia("(prefers-color-scheme: dark)")
const darkHighlighting = () => (darkMode.matches ? syntaxHighlighting(oneDarkHighlightStyle) : [])

/** The music a point-and-click link starts: a note with its octave marks
 * and duration, or a command such as `\fermata`.  Where none starts, the
 * link stands for one character, such as the `(` of a slur. */
const MUSIC_TOKEN = /^(?:\\(?:[A-Za-z]+(?:-[A-Za-z]+)*|.)|[^\s{}()<>|"\\[\]~^_-]+)/u

/** Creates the editor in `parent`; `onChange` gets the text after each
 * edit, `onSelect` the main selection (`{ from, to }`) after each change
 * of it that is not an edit, and null after each edit; `onRun` is bound
 * to Ctrl/Cmd+Enter. */
export function createEditor(parent, { onChange, onSelect, onRun }) {
  const highlighting = new Compartment()
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc: "",
      extensions: [
        Prec.highest(keymap.of([{ key: "Mod-Enter", run: () => (onRun(), true) }])),
        basicSetup,
        keymap.of([indentWithTab]),
        indentUnit.of("  "),
        EditorState.tabSize.of(2),
        lilypond(),
        highlighting.of(darkHighlighting()),
        EditorView.contentAttributes.of({ "aria-label": "LilyPond source", spellcheck: "false" }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            onChange(update.state.doc.toString())
            onSelect?.(null)
          } else if (update.selectionSet) {
            const { from, to } = update.state.selection.main
            onSelect?.({ from, to })
          }
        }),
      ],
    }),
  })

  darkMode.addEventListener("change", () => {
    view.dispatch({ effects: highlighting.reconfigure(darkHighlighting()) })
  })

  /** The text that a point-and-click link at line `line` (1-based),
   * `char` code points into it (0-based), stands for, as document
   * offsets; null where the text has no such line. */
  function linkRange(line, char) {
    const doc = view.state.doc
    if (line < 1 || line > doc.lines) return null
    const target = doc.line(line)
    const before = [...target.text].slice(0, char).join("")
    const rest = target.text.slice(before.length)
    const token = MUSIC_TOKEN.exec(rest)?.[0] ?? ""
    const from = target.from + before.length
    return { from, to: from + (token.length || ([...rest][0]?.length ?? 0)) }
  }

  return {
    view,
    linkRange,
    get value() {
      return view.state.doc.toString()
    },
    /** Replaces the whole text, as one undoable change. */
    set value(text) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: text },
        selection: { anchor: 0 },
        scrollIntoView: true,
      })
    },
    /** Selects the token at line `line`, column `column` (both 1-based,
     * as in LilyPond's messages). */
    goTo(line, column) {
      const doc = view.state.doc
      const target = doc.line(Math.min(Math.max(1, line), doc.lines))
      const from = Math.min(target.from + Math.max(0, column - 1), target.to)
      const token = /^\\?[^\s{}()<>|"]*/.exec(doc.sliceString(from, target.to))[0]
      view.dispatch({
        selection: { anchor: from, head: from + Math.max(token.length, Math.min(1, target.to - from)) },
        effects: EditorView.scrollIntoView(from, { y: "center" }),
      })
      view.focus()
    },
    /** Selects what a point-and-click link stands for (see `linkRange`). */
    select(line, char) {
      const range = linkRange(line, char)
      if (!range) return
      const { from, to } = range
      view.dispatch({
        selection: { anchor: from, head: to },
        effects: EditorView.scrollIntoView(from, { y: "nearest", yMargin: 40 }),
      })
      view.focus()
    },
  }
}
