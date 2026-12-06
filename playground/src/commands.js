import { lilypondLanguage } from "codemirror-lang-lilypond"

/** Whether `source` uses the command `name` (such as `\midi`).  Read from
 * the editor's syntax tree (`tree`, the editor's own if given, which it
 * keeps up to date as the text is edited), which tells commands from
 * comments, strings, Scheme code and longer command names. */
export function usesCommand(source, name, tree = lilypondLanguage.parser.parse(source)) {
  let found = false
  tree.iterate({
    enter: (node) => {
      if (found) return false
      if (node.name === "CommandName" && source.slice(node.from, node.to) === name) found = true
    },
  })
  return found
}
