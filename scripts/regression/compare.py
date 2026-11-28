"""Classifies the regression renderings in ours/ and ref/.

Categories per test:
  identical     all SVG pages equal apart from textedit links
  numeric       same elements, only numbers differ, all by < 0.002
  numeric-big   same structure, some number differs by more
  order         same multiset of lines, different order
  different     anything else (missing elements, text differences)
  ours-failed   lilypond wrote SVG, lilytub did not (or crashed)
  ref-failed    lilypond wrote no SVG
"""

import os
import re
import sys
from collections import Counter, defaultdict

HERE = os.environ["REGRESSION_DIR"]
LINK = re.compile(r'xlink:href="textedit://[^"]*"')
NUM = re.compile(r"-?\d+\.\d+|-?\d+")


def pages(d):
    if not os.path.isdir(d):
        return {}
    return {f: open(os.path.join(d, f), encoding="utf-8", errors="replace").read() for f in sorted(os.listdir(d)) if f.endswith(".svg")}


def norm(text):
    return LINK.sub('xlink:href=""', text).splitlines()


def numbers_close(a, b):
    """Same line apart from numbers; returns the largest difference or None."""
    if NUM.sub("#", a) != NUM.sub("#", b):
        return None
    na, nb = NUM.findall(a), NUM.findall(b)
    if len(na) != len(nb):
        return None
    return max((abs(float(x) - float(y)) for x, y in zip(na, nb)), default=0.0)


def classify(name):
    ours, ref = pages(os.path.join(HERE, "ours", name)), pages(os.path.join(HERE, "ref", name))
    if not ref:
        return "ref-failed", ""
    if set(ours) != set(ref):
        return "ours-failed", f"pages ours={len(ours)} ref={len(ref)}"
    worst = "identical"
    detail = ""
    rank = ["identical", "order", "numeric", "numeric-big", "different"]
    for page in ref:
        a, b = norm(ours[page]), norm(ref[page])
        if a == b:
            continue
        if Counter(a) == Counter(b):
            kind = "order"
        elif len(a) != len(b):
            kind = "different"
            detail = f"{page}: {len(a)} vs {len(b)} lines"
        else:
            kind = "numeric"
            maxdiff = 0.0
            for x, y in zip(a, b):
                if x == y:
                    continue
                d = numbers_close(x, y)
                if d is None:
                    kind = "different"
                    detail = f"{page}: {x.strip()[:100]} | {y.strip()[:100]}"
                    break
                maxdiff = max(maxdiff, d)
            if kind == "numeric" and maxdiff >= 0.002:
                kind = "numeric-big"
                detail = f"{page}: max diff {maxdiff:.4f}"
            elif kind == "numeric":
                detail = f"{page}: max diff {maxdiff:.4f}"
        if rank.index(kind) > rank.index(worst):
            worst = kind
    return worst, detail


def main():
    names = sorted(os.listdir(os.path.join(HERE, "ref")))
    groups = defaultdict(list)
    for name in names:
        kind, detail = classify(name)
        groups[kind].append((name, detail))
    for kind in ["identical", "order", "numeric", "numeric-big", "different", "ours-failed", "ref-failed"]:
        print(f"{kind:12} {len(groups[kind])}")
    verbose = len(sys.argv) > 1
    if verbose:
        for kind in sys.argv[1:]:
            print(f"\n== {kind}")
            for name, detail in groups[kind]:
                print(f"{name}  {detail}")


main()
