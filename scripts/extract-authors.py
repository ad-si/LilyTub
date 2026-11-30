#!/usr/bin/env python3
"""Writes AUTHORS.md from LilyPond's list of its authors
(Documentation/topdocs/AUTHORS.texi, which lays out the sections, and
Documentation/en/included/authors.itexi, which defines one macro with
the names of each section).

E-mail addresses and web sites are left out.

Usage: extract-authors.py LILYPOND_DIR OUTPUT.md
"""

import pathlib
import re
import sys

HEADER = """\
# Authors

LilyTub is written by Adrian Sieber. It is a port of GNU LilyPond, and
most of what it does was designed and written by LilyPond's authors:
the Scheme and `.ly` files in `crates/lilytub/data/` are theirs,
unmodified, and the Rust code in `crates/lilytub` ports their C++ code.
See [NOTICE.md](NOTICE.md) for the other projects LilyTub derives from.

The rest of this file is LilyPond's list of its authors, from
`Documentation/topdocs/AUTHORS.texi` of GNU LilyPond {version}:

> This file lists authors of LilyPond, and what they wrote. This list
> is alphabetically ordered by surname. This file lists people that have
> contributed over 100 lines of code or the equivalent.
"""


def macros(text: str) -> dict[str, str]:
    """The bodies of the @macro definitions, without comments."""
    bodies = {}
    for m in re.finditer(r"^@macro (\w+)\n(.*?)^@end macro", text, re.M | re.S):
        lines = [line for line in m.group(2).splitlines() if not re.match(r"@c\b", line)]
        bodies[m.group(1)] = "\n".join(lines)
    return bodies


def plain(text: str) -> str:
    """Texinfo text without e-mail addresses and web sites."""
    text = re.sub(r"@(email|uref)\{[^}]*\},?", "", text)
    text = text.replace("@@", "@")
    return " ".join(text.split()).strip(" ,")


def entries(body: str) -> list[str]:
    """The entries of a section: @item paragraphs, or a list separated by
    commas."""
    if "@itemize" in body:
        body = re.sub(r"@(end )?itemize", "", body)
        items = []
        for chunk in body.split("@item ")[1:]:
            name, _, role = chunk.partition(":")
            role = plain(role)
            items.append(f"**{plain(name)}**: {role}" if role else f"**{plain(name)}**")
        return items
    return [name for name in (plain(n) for n in body.split(",")) if name]


def main() -> None:
    lilypond, output = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    layout = (lilypond / "Documentation/topdocs/AUTHORS.texi").read_text(encoding="utf-8")
    bodies = macros((lilypond / "Documentation/en/included/authors.itexi").read_text(encoding="utf-8"))
    version = (lilypond / "VERSION").read_text(encoding="utf-8")
    version = ".".join(re.search(rf"^{key}=(\d+)", version, re.M).group(1) for key in ("MAJOR_VERSION", "MINOR_VERSION", "PATCH_LEVEL"))

    out = [HEADER.format(version=version)]
    # Headings not yet written: they are written with the first section
    # under them that has names, so that sections without names (the
    # current font designers) are left out.
    pending: list[str] = []
    for line in layout.splitlines():
        if m := re.match(r"@(sub|subsub)heading (.*)", line):
            if m.group(1) == "sub":
                pending = []
            elif pending and pending[-1].startswith("### "):
                pending.pop()
            pending.append(("## " if m.group(1) == "sub" else "### ") + m.group(2))
        elif (m := re.match(r"@(\w+)$", line)) and m.group(1) in bodies:
            names = entries(bodies[m.group(1)])
            if names:
                out.extend(heading + "\n" for heading in pending)
                pending = []
                out.append("\n".join(f"- {name}" for name in names) + "\n")
    output.write_text("\n".join(out), encoding="utf-8")


if __name__ == "__main__":
    main()
