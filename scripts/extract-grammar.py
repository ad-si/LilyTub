"""Extract the LilyPond grammar from upstream's bison source.

Usage:
    uv run --no-project python scripts/extract-grammar.py PARSER_YY OUT_DIR

Writes two files to OUT_DIR:

* ``lilypond.grammar``: the declarations and rules without semantic
  actions, in a simple line-based format read by the ``lalr`` crate:

      %token NAME ["alias"]      one per line, declaration order
      %left|%right|%nonassoc SYMBOL...   one precedence level per line
      %start SYMBOL
      N LHS: SYMBOL... [%prec SYMBOL]    one rule per line; N is its number

  Character tokens are written as ``'c'``.  Mid-rule actions become
  empty rules for generated nonterminals ``$@K``, as in bison.

* ``actions.txt``: for each rule number, the rule and the C++ text of its
  action, as reference for porting the actions to Rust.
"""

import re
import sys
from pathlib import Path


def split_sections(text):
    """Returns (declarations, rules); the epilogue is dropped."""
    parts = []
    i = 0
    start = 0
    in_prologue = False
    while i < len(text):
        if text.startswith("%{", i) and (i == 0 or text[i - 1] == "\n"):
            in_prologue = True
        elif text.startswith("%}", i) and in_prologue:
            in_prologue = False
        elif not in_prologue and text.startswith("%%", i) and (i == 0 or text[i - 1] == "\n"):
            parts.append(text[start:i])
            start = i + 2
            i += 2
            continue
        i += 1
    parts.append(text[start:])
    return parts[0], parts[1]


def strip_prologues(decls):
    return re.sub(r"^%\{.*?^%\}", "", decls, flags=re.S | re.M)


def strip_comments(text):
    out = []
    i = 0
    while i < len(text):
        c = text[i]
        if text.startswith("/*", i):
            j = text.find("*/", i + 2)
            i = len(text) if j < 0 else j + 2
            out.append(" ")
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = len(text) if j < 0 else j
        elif c == '"':
            j = i + 1
            while text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i : j + 1])
            i = j + 1
        elif c == "'":
            j = i + 1
            while text[j] != "'":
                j += 2 if text[j] == "\\" else 1
            out.append(text[i : j + 1])
            i = j + 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


def parse_declarations(decls):
    decls = strip_comments(strip_prologues(decls))
    tokens = []  # (name, alias or None)
    precedence = []  # (assoc, [symbols])
    start = None
    # Join continuation lines: a declaration runs until the next line
    # starting with '%'.
    chunks = re.split(r"\n(?=%)", decls)
    for chunk in chunks:
        chunk = " ".join(chunk.split())
        if not chunk.startswith("%"):
            continue
        word, _, rest = chunk.partition(" ")
        if word == "%token":
            items = re.findall(r'"(?:[^"\\]|\\.)*"|\'(?:[^\'\\]|\\.)*\'|<[^>]*>|[^\s]+', rest)
            name = None
            for item in items:
                if item.startswith("<"):
                    continue
                if item.startswith('"'):
                    if name is not None:
                        tokens[-1] = (name, item)
                elif re.fullmatch(r"\d+", item):
                    continue
                else:
                    name = item
                    tokens.append((name, None))
        elif word in ("%left", "%right", "%nonassoc", "%precedence"):
            symbols = re.findall(r"'(?:[^'\\]|\\.)*'|[^\s]+", rest)
            precedence.append((word, symbols))
        elif word == "%start":
            start = rest.strip()
    return tokens, precedence, start


class RuleScanner:
    def __init__(self, text):
        self.text = text
        self.pos = 0

    def skip_space(self):
        t = self.text
        while self.pos < len(t):
            if t[self.pos].isspace():
                self.pos += 1
            elif t.startswith("/*", self.pos):
                end = t.find("*/", self.pos + 2)
                self.pos = len(t) if end < 0 else end + 2
            elif t.startswith("//", self.pos):
                end = t.find("\n", self.pos)
                self.pos = len(t) if end < 0 else end
            else:
                break

    def action(self):
        """Reads a balanced {...} block starting at pos."""
        t = self.text
        assert t[self.pos] == "{"
        depth = 0
        i = self.pos
        while True:
            c = t[i]
            if t.startswith("/*", i):
                i = t.find("*/", i + 2) + 2
                continue
            if t.startswith("//", i):
                i = t.find("\n", i)
                continue
            if c == '"':
                i += 1
                while t[i] != '"':
                    i += 2 if t[i] == "\\" else 1
            elif c == "'":
                i += 1
                while t[i] != "'":
                    i += 2 if t[i] == "\\" else 1
            elif c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    block = t[self.pos : i + 1]
                    self.pos = i + 1
                    return block
            i += 1

    def next(self):
        """Returns (kind, text) or None at the end."""
        self.skip_space()
        t = self.text
        if self.pos >= len(t):
            return None
        c = t[self.pos]
        if c == "{":
            return ("action", self.action())
        if c in ":|;":
            self.pos += 1
            return (c, c)
        if c == "'":
            j = self.pos + 1
            while t[j] != "'":
                j += 2 if t[j] == "\\" else 1
            tok = t[self.pos : j + 1]
            self.pos = j + 1
            return ("sym", tok)
        if c == '"':
            j = self.pos + 1
            while t[j] != '"':
                j += 2 if t[j] == "\\" else 1
            tok = t[self.pos : j + 1]
            self.pos = j + 1
            return ("alias", tok)
        m = re.compile(r"%?[A-Za-z_][A-Za-z_0-9.-]*").match(t, self.pos)
        if not m:
            raise SystemExit(f"cannot scan rules at offset {self.pos}: {t[self.pos:self.pos + 40]!r}")
        self.pos = m.end()
        word = m.group(0)
        if word.startswith("%"):
            return ("directive", word)
        return ("sym", word)


def parse_rules(text, aliases):
    scanner = RuleScanner(text)
    rules = []  # dicts: lhs, rhs, prec, action, note
    midrule_count = 0
    tok = scanner.next()
    while tok is not None:
        kind, lhs = tok
        if kind != "sym":
            raise SystemExit(f"expected rule name, got {tok!r}")
        colon = scanner.next()
        if colon[0] != ":":
            raise SystemExit(f"expected ':' after {lhs}, got {colon!r}")
        done = False
        while not done:
            rhs = []
            prec = None
            pending_action = None
            pre_rules = []

            def flush_midrule():
                nonlocal pending_action, midrule_count
                if pending_action is not None:
                    midrule_count += 1
                    name = f"$@{midrule_count}"
                    pre_rules.append(
                        {
                            "lhs": name,
                            "rhs": [],
                            "prec": None,
                            "action": pending_action,
                            "note": f"mid-rule action of `{lhs}' after {len(rhs)} symbol(s): {' '.join(rhs) or '(none)'}",
                        }
                    )
                    rhs.append(name)
                    pending_action = None

            while True:
                tok = scanner.next()
                if tok is None:
                    raise SystemExit(f"unexpected end of grammar in rule {lhs}")
                kind, value = tok
                if kind == "action":
                    flush_midrule()
                    pending_action = value
                elif kind == "sym":
                    flush_midrule()
                    rhs.append(value)
                elif kind == "alias":
                    flush_midrule()
                    if value not in aliases:
                        raise SystemExit(f"unknown token alias {value} in rule {lhs}")
                    rhs.append(aliases[value])
                elif kind == "directive":
                    if value == "%prec":
                        prec = scanner.next()[1]
                    elif value == "%empty":
                        pass
                    else:
                        raise SystemExit(f"unsupported directive {value} in rule {lhs}")
                elif kind in ("|", ";"):
                    rules.extend(pre_rules)
                    rules.append({"lhs": lhs, "rhs": rhs, "prec": prec, "action": pending_action, "note": None})
                    done = kind == ";"
                    break
                else:
                    raise SystemExit(f"unexpected {tok!r} in rule {lhs}")
        tok = scanner.next()
    return rules


def main():
    source, out_dir = Path(sys.argv[1]), Path(sys.argv[2])
    text = source.read_text(encoding="utf-8")
    decls, rules_text = split_sections(text)
    tokens, precedence, start = parse_declarations(decls)
    aliases = {alias: name for name, alias in tokens if alias}
    rules = parse_rules(rules_text, aliases)
    if start is None:
        start = rules[0]["lhs"]

    out_dir.mkdir(parents=True, exist_ok=True)
    lines = [
        "# The LilyPond grammar, extracted from lily/parser.yy of GNU LilyPond",
        "# by scripts/extract-grammar.py.  Do not edit by hand.",
        "",
    ]
    for name, alias in tokens:
        lines.append(f"%token {name}" + (f" {alias}" if alias else ""))
    lines.append("")
    for assoc, symbols in precedence:
        lines.append(f"{assoc} {' '.join(symbols)}")
    lines.append("")
    lines.append(f"%start {start}")
    lines.append("")
    for number, rule in enumerate(rules, start=1):
        prec = f" %prec {rule['prec']}" if rule["prec"] else ""
        lines.append(f"{number} {rule['lhs']}: {' '.join(rule['rhs'])}{prec}".rstrip())
    (out_dir / "lilypond.grammar").write_text("\n".join(lines) + "\n", encoding="utf-8")

    actions = [
        "Semantic actions of the LilyPond grammar, extracted from lily/parser.yy",
        "of GNU LilyPond by scripts/extract-grammar.py, as reference for porting.",
        "",
    ]
    for number, rule in enumerate(rules, start=1):
        actions.append(f"### {number} {rule['lhs']}: {' '.join(rule['rhs']) or '%empty'}")
        if rule["note"]:
            actions.append(f"### ({rule['note']})")
        actions.append(rule["action"] if rule["action"] else "/* default action: $$ = $1 */")
        actions.append("")
    (out_dir / "actions.txt").write_text("\n".join(actions), encoding="utf-8")

    nonterminals = {r["lhs"] for r in rules}
    with_actions = sum(1 for r in rules if r["action"])
    print(f"{len(tokens)} tokens, {len(nonterminals)} nonterminals, {len(rules)} rules ({with_actions} with actions), start: {start}")


if __name__ == "__main__":
    main()
