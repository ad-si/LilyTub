#!/usr/bin/env python3
"""Benchmark lilytub against the reference lilypond.

Each case is compiled by both programs in a fresh scratch directory; wall
time, CPU time and peak RSS come from wait4(2). Reports the median over
--runs runs after --warmup unmeasured runs, and checks that both programs
produced the same output files byte for byte.

    uv run --no-project python scripts/bench.py [--runs N] [--warmup N]
        [--lilypond PATH] [--lilytub PATH] [--lilypond-arg ARG]...
        [--lilytub-arg ARG]... [CASE...]

--lilypond-arg passes an extra argument to lilypond only, e.g.
--lilypond-arg=-dbackend=cairo, and --lilytub-arg one to lilytub only, e.g.
--lilytub-arg=-dbackend=ps. Outputs are then not compared, since the
two programs no longer use the same backend. To compare LilyTub's default
PDF output (krilla) with its PDF output through Ghostscript:

    uv run --no-project python scripts/bench.py \
        --lilypond "$PWD/target/release/lilytub" --lilypond-arg=-dbackend=ps

LilyTub writes PDF with krilla by default and LilyPond with Ghostscript;
their PDF files are not compared.
"""

import argparse
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGRESSION = ROOT / "upstream/lilypond/input/regression"
TEXTEDIT = re.compile(rb"textedit://[^\"]*/([^/\"]*)\"")


def big_score(measures: int, staves: int) -> str:
    """A synthetic score: STAVES staves of MEASURES measures of mixed
    rhythms, beams, slurs, dynamics, accidentals and lyrics."""
    pattern = [
        "c'8( d' e' f') g'4-. a'8[ b']",
        "c''4\\p b'8 a' g'2~",
        "g'4 fis'8 e' d'4 r",
        "\\tuplet 3/2 { e'8 f' g' } a'4 bes'16 a' g' f' e'4\\f",
        "<c' e' g'>2 <d' f' a'>4.( b'8)",
        "c''16 b' a' g' f' e' d' c' d'2\\>",
        "e'4\\! r8 g' c''4-> g'",
        "a'2. r4",
    ]
    clefs = ["treble", "treble", "alto", "bass"]
    out = ['\\version "2.26.0"', '\\header { title = "Benchmark" composer = "Synthetic" }']
    out.append("\\score { <<")
    for s in range(staves):
        bars = []
        for m in range(measures):
            bar = pattern[(m + s) % len(pattern)]
            if clefs[s % 4] == "bass":
                bar = bar.replace("'", "")
            bars.append(bar)
            if m % 16 == 15:
                bars.append('\\bar "||"')
        music = " |\n".join(bars)
        out.append(f'\\new Staff \\with {{ instrumentName = "Voice {s + 1}" }} {{')
        out.append(f'\\clef {clefs[s % 4]} \\key g \\major \\time 4/4')
        out.append(music)
        out.append("}")
        if s == 0:
            out.append("\\addlyrics { \\repeat unfold %d { la la la la la } }" % measures)
    out.append(">> \\layout { } \\midi { } }")
    return "\n".join(out) + "\n"


TRIVIAL = '\\version "2.26.0"\n{ c\'4 }\n'


def cases():
    reg = lambda name: (REGRESSION / f"{name}.ly").read_text()
    return {
        # name: (source, extra args)
        "trivial-svg": (TRIVIAL, ["--svg"]),
        "trivial-pdf": (TRIVIAL, ["--pdf"]),
        "morgenlied-svg": (reg("morgenlied"), ["--svg"]),
        "morgenlied-pdf": (reg("morgenlied"), ["--pdf"]),
        "les-nereides-svg": (reg("les-nereides"), ["--svg"]),
        "les-nereides-pdf": (reg("les-nereides"), ["--pdf"]),
        "baerenreiter-sarabande-svg": (reg("baerenreiter-sarabande"), ["--svg"]),
        "typography-demo-svg": (reg("typography-demo"), ["--svg"]),
        "big-100x4-svg": (big_score(100, 4), ["--svg"]),
        "big-100x4-pdf": (big_score(100, 4), ["--pdf"]),
        "big-200x8-svg": (big_score(200, 8), ["--svg"]),
        "big-200x8-pdf": (big_score(200, 8), ["--pdf"]),
        "big-800x8-pdf": (big_score(800, 8), ["--pdf"]),
    }


def run_once(prog, args, src, workdir):
    d = Path(tempfile.mkdtemp(dir=workdir))
    (d / "in.ly").write_text(src)
    with open(d / "log.txt", "wb") as log:
        t0 = time.perf_counter()
        p = subprocess.Popen([prog, *args, "-I", str(REGRESSION), "in.ly"], cwd=d, stdout=log, stderr=log)
        _, status, ru = os.wait4(p.pid, 0)
        wall = time.perf_counter() - t0
    if os.waitstatus_to_exitcode(status) != 0:
        sys.exit(f"{prog} failed on {d}/in.ly; see {d}/log.txt")
    rss = ru.ru_maxrss if sys.platform == "darwin" else ru.ru_maxrss * 1024
    return d, wall, ru.ru_utime + ru.ru_stime, rss


def outputs(d):
    return sorted(f.name for f in d.iterdir() if f.name not in ("in.ly", "log.txt"))


def same_outputs(a, b):
    fa, fb = outputs(a), outputs(b)
    if fa != fb:
        return False
    for f in fa:
        if f.endswith(".pdf"):
            continue  # Ghostscript embeds creation dates and IDs
        # textedit links embed absolute paths (of the input file, or of the
        # program's own .ly files); keep only the file name.
        if TEXTEDIT.sub(rb'textedit://\1"', (a / f).read_bytes()) != TEXTEDIT.sub(
            rb'textedit://\1"', (b / f).read_bytes()
        ):
            return False
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--warmup", type=int, default=1)
    ap.add_argument("--lilypond", default=shutil.which("lilypond"))
    ap.add_argument("--lilytub", default=str(ROOT / "target/release/lilytub"))
    ap.add_argument("--lilypond-arg", action="append", default=[])
    ap.add_argument("--lilytub-arg", action="append", default=[])
    ap.add_argument("case", nargs="*")
    a = ap.parse_args()
    all_cases = cases()
    selected = a.case or list(all_cases)
    progs = {"lilypond": a.lilypond, "lilytub": a.lilytub}
    extra = {"lilypond": a.lilypond_arg, "lilytub": a.lilytub_arg}

    hdr = f"{'case':28} {'lilypond':>9} {'lilytub':>9} {'speedup':>8} {'RSS lp':>8} {'RSS tub':>8} {'CPU lp':>7} {'CPU tub':>7}  same"
    print(hdr)
    print("-" * len(hdr))
    with tempfile.TemporaryDirectory() as work:
        for name in selected:
            src, args = all_cases[name]
            res, last = {}, {}
            for side, prog in progs.items():
                side_args = [*extra[side], *args]
                for _ in range(a.warmup):
                    shutil.rmtree(run_once(prog, side_args, src, work)[0])
                walls, cpus, rsss = [], [], []
                for _ in range(a.runs):
                    d, w, c, r = run_once(prog, side_args, src, work)
                    walls.append(w)
                    cpus.append(c)
                    rsss.append(r)
                    if side in last:
                        shutil.rmtree(last[side])
                    last[side] = d
                res[side] = (statistics.median(walls), statistics.median(cpus), max(rsss))
            if a.lilypond_arg or a.lilytub_arg:
                same = "n/a"
            else:
                same = "yes" if same_outputs(last["lilypond"], last["lilytub"]) else "NO"
            (wd, cd, rd), (wt, ct, rt) = res["lilypond"], res["lilytub"]
            print(
                f"{name:28} {wd:8.3f}s {wt:8.3f}s {wd / wt:7.1f}x {rd / 2**20:6.0f}MB {rt / 2**20:6.0f}MB"
                f" {cd:6.2f}s {ct:6.2f}s  {same}",
                flush=True,
            )


if __name__ == "__main__":
    main()
