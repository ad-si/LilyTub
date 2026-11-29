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

/** Creates the editor in `parent`; `onChange` gets the text after each
 * edit, `onRun` is bound to Ctrl/Cmd+Enter. */
export function createEditor(parent, { onChange, onRun }) {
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
          if (update.docChanged) onChange(update.state.doc.toString())
        }),
      ],
    }),
  })

  darkMode.addEventListener("change", () => {
    view.dispatch({ effects: highlighting.reconfigure(darkHighlighting()) })
  })

  return {
    view,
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
  }
}
