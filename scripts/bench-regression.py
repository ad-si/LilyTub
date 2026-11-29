#!/usr/bin/env python3
"""Time lilytub and the reference lilypond on LilyPond's regression tests.

Renders every test (or the given ones) one after the other with each
program, in a fresh scratch directory per run, and reports the total wall
and CPU time, the median and the smallest per-test speedup, and the mean
peak RSS. Times and RSS come from wait4(2). Tests that fail or time out
with either program are left out of the statistics and listed.

    uv run --no-project python scripts/bench-regression.py --format pdf|svg
        [--lilypond PATH] [--lilytub PATH] [--lilypond-arg ARG]...
        [--timeout SECONDS] [TEST.ly...]

--lilypond-arg passes an extra argument to lilypond only, e.g.
--lilypond-arg=-dbackend=cairo.
"""

import argparse
import os
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGRESSION = ROOT / "upstream/lilypond/input/regression"


def run_once(prog, args, test, workdir, timeout):
    """Returns (ok, wall, cpu, rss_bytes)."""
    d = Path(tempfile.mkdtemp(dir=workdir))
    shutil.copy(test, d)
    try:
        with open(d / "log.txt", "wb") as log:
            t0 = time.perf_counter()
            p = subprocess.Popen(
                [prog, *args, "-I", str(test.parent), test.name],
                cwd=d,
                stdout=log,
                stderr=log,
                start_new_session=True,
            )
            deadline = t0 + timeout
            while True:
                pid, status, ru = os.wait4(p.pid, os.WNOHANG)
                if pid:
                    break
                if time.perf_counter() > deadline:
                    os.killpg(p.pid, signal.SIGKILL)
                    _, status, ru = os.wait4(p.pid, 0)
                    status = None
                    break
                time.sleep(0.002)
            wall = time.perf_counter() - t0
    finally:
        shutil.rmtree(d)
    ok = status is not None and os.waitstatus_to_exitcode(status) == 0
    rss = ru.ru_maxrss if sys.platform == "darwin" else ru.ru_maxrss * 1024
    return ok, wall, ru.ru_utime + ru.ru_stime, rss


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--format", choices=["pdf", "svg"], required=True)
    ap.add_argument("--lilypond", default=shutil.which("lilypond"))
    ap.add_argument("--lilytub", default=str(ROOT / "target/release/lilytub"))
    ap.add_argument("--lilypond-arg", action="append", default=[])
    ap.add_argument("--timeout", type=float, default=300)
    ap.add_argument("test", nargs="*", type=Path)
    a = ap.parse_args()
    tests = a.test or sorted(REGRESSION.glob("*.ly"))
    fmt = f"--{a.format}"
    sides = {
        "lilypond": (a.lilypond, [*a.lilypond_arg, fmt]),
        "lilytub": (a.lilytub, [fmt]),
    }

    res = {side: {} for side in sides}
    with tempfile.TemporaryDirectory() as work:
        for i, test in enumerate(tests, 1):
            for side, (prog, args) in sides.items():
                res[side][test.name] = run_once(prog, args, test, work, a.timeout)
            if i % 100 == 0:
                print(f"{i}/{len(tests)}", file=sys.stderr, flush=True)

    failed = {side: sorted(n for n, r in rs.items() if not r[0]) for side, rs in res.items()}
    names = [t.name for t in tests if res["lilypond"][t.name][0] and res["lilytub"][t.name][0]]
    lp, tub = res["lilypond"], res["lilytub"]

    print(f"{len(names)} of {len(tests)} tests succeeded with both programs")
    for side, ns in failed.items():
        if ns:
            print(f"failed with {side} ({len(ns)}): {' '.join(ns)}")
    for label, k in (("wall", 1), ("CPU", 2)):
        tlp = sum(lp[n][k] for n in names)
        ttub = sum(tub[n][k] for n in names)
        sp = {n: lp[n][k] / tub[n][k] for n in names}
        slowest = min(sp, key=sp.get)
        print(
            f"{label:4}: lilypond {tlp:7.1f} s, lilytub {ttub:7.1f} s, total {tlp / ttub:.2f}x,"
            f" median {statistics.median(sp.values()):.2f}x, slowest {sp[slowest]:.2f}x ({slowest})"
        )
    slower = [n for n in names if tub[n][1] >= lp[n][1]]
    if slower:
        print(f"lilytub not faster (wall) on {len(slower)}: {' '.join(slower)}")
    rlp = statistics.mean(lp[n][3] for n in names) / 2**20
    rtub = statistics.mean(tub[n][3] for n in names) / 2**20
    print(f"mean peak RSS: lilypond {rlp:.0f} MB, lilytub {rtub:.0f} MB")
    bigger = [n for n in names if tub[n][3] > lp[n][3]]
    if bigger:
        print(f"lilytub uses more memory on {len(bigger)}: {' '.join(bigger)}")


if __name__ == "__main__":
    main()
