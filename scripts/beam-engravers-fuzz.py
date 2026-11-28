#!/usr/bin/env python3
"""Generates random music for the tests of the beam and tuplet engravers
(crates/lilypot/tests/engravers/beams-fuzz*.ly).

    uv run --no-project python scripts/beam-engravers-fuzz.py SEED COUNT [layout] > FILE.ly

The output is a program of COUNT random music expressions for `\\engrave`
(see beam-engravers.ily): rhythms of beamable and unbeamable notes, rests and
skips, with manual beams, \\noBeam, tuplets (also nested), grace notes,
chord tremolos, changes of the time signature and of the settings that
steer automatic beaming and beam subdivision.  Record LilyPond's output
with `scripts/parse-tests.sh record FILE.ly` and compare
with `scripts/parse-tests.sh diff FILE.ly`.

With `layout`, the program also prints the layout of the beams (the
beaming, the beam segments and the stencils; see beam-engravers.ily).
"""

import random
import sys

DURATIONS = ["8", "8", "8", "16", "16", "16", "32", "4", "8.", "16.", "4.", "64", "2"]
SHORT = ["8", "16", "16", "32", "8.", "16."]
TIMES = ["4/4", "3/4", "2/4", "6/8", "9/8", "12/8", "5/8", "7/8", "3/8", "2/2", "5/4", "3,2 5/8", "2,2,3 7/8"]
TUPLETS = ["3/2", "3/2", "3/2", "5/4", "6/4", "7/4", "2/3", "4/3", "9/8", "5/3"]
SETTINGS = [
    "\\set subdivideBeams = ##t",
    "\\set subdivideBeams = ##f",
    "\\set strictBeatBeaming = ##t",
    "\\set respectIncompleteBeams = ##t",
    "\\set beamMinimumSubdivision = #1/8",
    "\\set beamMinimumSubdivision = #1/16",
    "\\set beamMaximumSubdivision = #1/8",
    "\\set beamMaximumSubdivision = #1/16",
    "\\set Timing.beatBase = #1/8",
    "\\set Timing.beatStructure = 2,2",
    "\\set Timing.beatStructure = 3,3,2",
    "\\set Timing.beatStructure = 1,1,1,1",
    "\\set Timing.beamExceptions = #'()",
    "\\set Timing.beamHalfMeasure = ##f",
    "\\autoBeamOff",
    "\\autoBeamOn",
    "\\set tupletFullLength = ##t",
    "\\set tupletFullLength = ##f",
    "\\cadenzaOn",
    "\\cadenzaOff",
]
SCRIPTS = ["", "", "", "", "", "", "->", "-1", "-.", "\\f", "\\2"]


class Gen:
    def __init__(self, seed):
        self.r = random.Random(seed)
        # Whether a manual beam is open: brackets must match, since an
        # unterminated beam is a warning with a position that depends on
        # nothing we want to test here more than once.
        self.beam_open = False

    def pick(self, items):
        return self.r.choice(items)

    def note(self, durations, in_grace=False):
        dur = self.pick(durations)
        kind = self.r.random()
        if kind < 0.10:
            return f"r{dur}"
        if kind < 0.14:
            return f"s{dur}"
        text = f"<c' e'>{dur}" if kind < 0.20 else f"c'{dur}"
        if not in_grace:
            text += self.pick(SCRIPTS)
        mark = self.r.random()
        if mark < 0.08 and not self.beam_open:
            self.beam_open = True
            text += "["
        elif mark < 0.20 and self.beam_open:
            self.beam_open = False
            text += "]"
        elif mark < 0.23:
            text = "\\noBeam " + text if False else text + "\\noBeam"
        return text

    def close_beam(self, items):
        """Ends an open manual beam on a note of its own."""
        if self.beam_open:
            self.beam_open = False
            items.append("c'8]")

    def group(self, depth, durations, in_grace=False):
        items = []
        for _ in range(self.r.randint(1, 6)):
            kind = self.r.random()
            if kind < 0.12 and depth < 3:
                inner = self.group(depth + 1, SHORT, in_grace)
                items.append(f"\\tuplet {self.pick(TUPLETS)} {{ {inner} }}")
            elif kind < 0.18 and depth == 0 and not in_grace:
                was_open = self.beam_open
                self.beam_open = False
                inner = self.group(1, ["16", "16", "8", "32"], True)
                self.close_beam_inline()
                self.beam_open = was_open
                items.append(f"\\grace {{ {inner} }}")
            elif kind < 0.22 and depth == 0 and not in_grace and not self.beam_open:
                count = self.pick([2, 4, 8, 3])
                dur = self.pick(["16", "32", "8"])
                items.append(f"\\repeat tremolo {count} {{ c'{dur} e'{dur} }}")
            elif kind < 0.27 and depth == 0 and not in_grace:
                items.append(self.pick(SETTINGS))
            elif kind < 0.31 and depth == 0 and not in_grace and not self.beam_open:
                items.append(f"\\time {self.pick(TIMES)}")
            else:
                items.append(self.note(durations, in_grace))
        return " ".join(items)

    def close_beam_inline(self):
        # A beam opened inside grace notes is left open on purpose now and
        # then: the grace engraver reports it as unterminated at the end.
        self.beam_open = False

    def expression(self):
        self.beam_open = False
        items = []
        if self.r.random() < 0.5:
            items.append(f"\\time {self.pick(TIMES)}")
        if self.r.random() < 0.15:
            items.append(f"\\partial {self.pick(['8', '16', '4', '8.'])}")
        for _ in range(self.r.randint(1, 5)):
            items.append(self.group(0, DURATIONS))
        self.close_beam(items)
        return "{ " + " ".join(items) + " }"


def main():
    seed = int(sys.argv[1])
    count = int(sys.argv[2])
    gen = Gen(seed)
    print('\\version "2.26.0"')
    print('\\include "beam-engravers.ily"')
    print()
    layout = len(sys.argv) > 3 and sys.argv[3] == "layout"
    print(f"%% Generated by scripts/beam-engravers-fuzz.py {seed} {count}{' layout' if layout else ''}.")
    if layout:
        print("#(set! engrave-layout #t)")
    for _ in range(count):
        print(f"\\engrave {gen.expression()}")


if __name__ == "__main__":
    main()
