// LilyPond (with embedded Scheme) for CodeMirror: a stream tokenizer,
// indentation by bracket depth, and a highlight style.

import { HighlightStyle, StreamLanguage, LanguageSupport, syntaxHighlighting } from "@codemirror/language"
import { Tag, tags } from "@lezer/highlight"

/** Commands that structure a file, rather than produce music. */
const KEYWORDS = new Set(
  `version include language header score book bookpart paper layout midi new context with
  relative fixed absolute transpose repeat alternative volta unfold percent tremolo segno
  markup markuplist lyricmode lyricsto addlyrics chordmode chords drummode drums figuremode
  figures notemode override revert set unset once tweak temporary undo remove consists
  defaultchild accepts denies alias name type description times tuplet grace acciaccatura
  appoggiatura afterGrace partial bar time key clef tempo mark break pageBreak noBreak
  voiceOne voiceTwo voiceThree voiceFour oneVoice change`.split(/\s+/),
)

const SCHEME_KEYWORDS = new Set(
  `define define-public define-music-function define-markup-command define-scheme-function
  define-void-function define-event-function define-syntax define-syntax-rule define-macro
  lambda let let* letrec letrec* if cond case when unless else and or not begin set! do
  quote quasiquote unquote`.split(/\s+/),
)

const DYNAMICS = /^(?:p{1,5}|f{1,5}|mp|mf|sf|sfz|sff|sp|spp|fp|rfz|n|cresc|decresc|dim|[<>!])$/

const note = Tag.define()
const duration = Tag.define()
const command = Tag.define()
const dynamic = Tag.define()
const schemeMarker = Tag.define()

const tokenTable = {
  note,
  duration,
  command,
  dynamic,
  schemeMarker,
}

const lily = (embedded = false) => ({ mode: "lily", embedded, depth: 0 })

/** The state is a stack of modes: LilyPond, a Scheme list (with its
 * parenthesis depth), or LilyPond embedded in Scheme with #{ … #}. */
function startState() {
  return { stack: [lily()], inString: false, inBlockComment: false, pendingScheme: false }
}

function copyState(state) {
  return { ...state, stack: state.stack.map((frame) => ({ ...frame })) }
}

function readString(stream, state) {
  let escaped = false
  let ch
  while ((ch = stream.next()) != null) {
    if (ch === '"' && !escaped) {
      state.inString = false
      return "string"
    }
    escaped = !escaped && ch === "\\"
  }
  state.inString = true
  return "string"
}

function tokenLily(stream, state, frame) {
  if (state.pendingScheme) {
    // Just after # or $: a list starts Scheme mode; anything else is one
    // Scheme datum.
    state.pendingScheme = false
    if (stream.match(/^['`,]*\(/, false)) {
      stream.match(/^['`,]*/)
      state.stack.push({ mode: "scheme", depth: 0 })
      return tokenScheme(stream, state, state.stack.at(-1))
    }
    if (stream.peek() === '"') {
      stream.next()
      return readString(stream, state)
    }
    if (stream.match(/^\\./)) return "string"
    if (stream.match(/^#?[tf](?![\w-])/) || stream.match(/^-?\d+(?:\.\d+)?(?:\/\d+)?/)) return "number"
    if (stream.match(/^'[^\s(){}"<>|]+/)) return "atom"
    if (stream.match(/^[^\s(){}"<>|]+/)) return "variableName"
    // Not a datum (say `#{` outside Scheme): the tokenizer must advance.
    stream.next()
    return null
  }
  if (frame.embedded && stream.match("#}")) {
    state.stack.pop()
    return "schemeMarker"
  }
  if (stream.match("%{")) {
    state.inBlockComment = true
    return tokenBlockComment(stream, state)
  }
  if (stream.match(/^%.*/)) return "comment"
  if (stream.peek() === '"') {
    stream.next()
    return readString(stream, state)
  }
  if (stream.match(/^[#$]/)) {
    state.pendingScheme = true
    return "schemeMarker"
  }
  const cmd = stream.match(/^\\([a-zA-Z]+(?:[-_][a-zA-Z]+)*|[^a-zA-Z\s])/)
  if (cmd) {
    if (KEYWORDS.has(cmd[1])) return "keyword"
    if (DYNAMICS.test(cmd[1])) return "dynamic"
    return "command"
  }
  if (stream.match("<<") || stream.eat("{")) {
    frame.depth++
    return "bracket"
  }
  if (stream.match(">>") || stream.eat("}")) {
    frame.depth = Math.max(0, frame.depth - 1)
    return "bracket"
  }
  if (stream.match(/^[<>]/)) return "bracket"
  if (stream.eat("|")) return "separator"
  // A variable being defined: name at the start of a line, before `=`.
  if (stream.sol() && stream.match(/^[a-zA-Z][a-zA-Z-]*(?=\s*=)/)) return "definition"
  const before = stream.pos > 0 ? stream.string[stream.pos - 1] : " "
  if (!/[\w-]/.test(before)) {
    if (
      stream.match(
        /^(?:[a-g](?:isis|eses|is|es|ih|eh|s)?|[rRsq])[',]*[!?]?(?=[\d\s|}<>~()[\]\\.:*=,^_\-]|$)/,
      )
    ) {
      return "note"
    }
    if (stream.match(/^\d+\.*/)) return "duration"
  }
  if (stream.match(/^\*\d+(?:\/\d+)?/)) return "duration"
  if (stream.match(/^(?:[~()[\]^_]|-[.>^+!_|-]?)/)) return "operator"
  if (stream.match(/^[a-zA-Z][\w-]*/)) return null
  stream.next()
  return null
}

function tokenScheme(stream, state, frame) {
  if (stream.match(/^;.*/)) return "comment"
  if (stream.peek() === '"') {
    stream.next()
    return readString(stream, state)
  }
  if (stream.match("#{")) {
    state.stack.push(lily(true))
    return "schemeMarker"
  }
  if (stream.eat("(")) {
    frame.depth++
    return "paren"
  }
  if (stream.eat(")")) {
    frame.depth--
    if (frame.depth <= 0) state.stack.pop()
    return "paren"
  }
  if (stream.match(/^#\\(?:[a-zA-Z]+|.)/)) return "string"
  if (stream.match(/^#(?:t|f|true|false)(?![\w-])/)) return "bool"
  if (stream.match(/^-?\d+(?:\.\d+)?(?:\/\d+)?(?![\w-])/)) return "number"
  if (stream.match(/^'[^\s()'"]+/)) return "atom"
  if (stream.match(/^['`,@]+/)) return "operator"
  const word = stream.match(/^[^\s()'"`,;]+/)
  if (word) {
    if (SCHEME_KEYWORDS.has(word[0])) return "keyword"
    // The car of a list: a procedure or macro call.
    const prev = stream.string.slice(0, stream.start).trimEnd()
    if (prev.endsWith("(")) return "function"
    return "variableName"
  }
  stream.next()
  return null
}

function tokenBlockComment(stream, state) {
  if (stream.skipTo("%}")) {
    stream.match("%}")
    state.inBlockComment = false
  } else {
    stream.skipToEnd()
  }
  return "comment"
}

const parser = {
  name: "lilypond",
  startState,
  copyState,
  token(stream, state) {
    if (state.inBlockComment) return tokenBlockComment(stream, state)
    if (state.inString) return readString(stream, state)
    if (!state.pendingScheme && stream.eatSpace()) return null
    if (state.pendingScheme && stream.eatSpace()) {
      state.pendingScheme = false
      return null
    }
    const frame = state.stack.at(-1)
    return frame.mode === "scheme" ? tokenScheme(stream, state, frame) : tokenLily(stream, state, frame)
  },
  indent(state, textAfter, context) {
    // One unit per open brace, << and Scheme parenthesis; a line that
    // starts by closing one goes back a level.
    let depth = 0
    for (const frame of state.stack) depth += frame.depth
    if (/^\s*(?:\}|>>|\))/.test(textAfter)) depth--
    return Math.max(0, depth) * context.unit
  },
  languageData: {
    commentTokens: { line: "%", block: { open: "%{", close: "%}" } },
    closeBrackets: { brackets: ["(", "[", "{", '"'] },
  },
  tokenTable: {
    ...tokenTable,
    definition: tags.definition(tags.variableName),
    function: tags.function(tags.variableName),
    paren: tags.paren,
    separator: tags.separator,
    bool: tags.bool,
  },
}

export const lilypondLanguage = StreamLanguage.define(parser)

export const lilypondHighlightStyle = HighlightStyle.define([
  { tag: tags.comment, class: "tok-comment" },
  { tag: tags.string, class: "tok-string" },
  { tag: tags.keyword, class: "tok-keyword" },
  { tag: command, class: "tok-command" },
  { tag: dynamic, class: "tok-dynamic" },
  { tag: note, class: "tok-note" },
  { tag: duration, class: "tok-duration" },
  { tag: [tags.number, tags.bool], class: "tok-number" },
  { tag: tags.atom, class: "tok-atom" },
  { tag: [tags.bracket, tags.paren], class: "tok-bracket" },
  { tag: tags.separator, class: "tok-bar" },
  { tag: tags.operator, class: "tok-operator" },
  { tag: tags.definition(tags.variableName), class: "tok-definition" },
  { tag: tags.function(tags.variableName), class: "tok-function" },
  { tag: schemeMarker, class: "tok-scheme-marker" },
])

export function lilypond() {
  return new LanguageSupport(lilypondLanguage, [syntaxHighlighting(lilypondHighlightStyle)])
}
