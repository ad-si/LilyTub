#!/usr/bin/env python3
"""Generates random music for the beam and tuplet layout tests
(crates/lilytub/tests/typeset).

    uv run --no-project python scripts/typeset-fuzz.py SEED COUNT > FILE.ly

The output is a program of COUNT random scores that are typeset
completely; dump.ily then prints the layout of the beams, their stems,
the rests, the tuplet brackets and the tuplet numbers.  The music mixes
melodic lines with leaps (for knees), chords, accidentals, rests under
beams, manual and automatic beams, tuplets (also nested and unbeamed),
grace notes, two voices, cross-staff notes and overrides of the
properties that steer the layout of beams and tuplet brackets.  Record
LilyPond's output with `SUITES=typeset scripts/parse-tests.sh record
FILE.ly` and compare with `SUITES=typeset scripts/parse-tests.sh diff
FILE.ly`.
"""

import random
import sys

NAMES = ["c", "d", "e", "f", "g", "a", "b"]
ACCIDENTALS = ["", "", "", "", "", "", "is", "es"]
TIMES = ["4/4", "3/4", "2/4", "6/8", "9/8", "5/8", "2/2"]
TUPLETS = ["3/2", "3/2", "3/2", "5/4", "6/4", "7/4", "2/3", "4/3"]
SCRIPTS = ["", "", "", "", "", "", "", "->", "-.", "-1", "\\f", "(", ")"]
OVERRIDES = [
    "\\override Beam.damping = #0",
    "\\override Beam.damping = #2.5",
    "\\override Beam.damping = #+inf.0",
    "\\revert Beam.damping",
    "\\override Beam.auto-knee-gap = #2",
    "\\override Beam.auto-knee-gap = ##f",
    "\\revert Beam.auto-knee-gap",
    "\\override Beam.grow-direction = #RIGHT",
    "\\override Beam.grow-direction = #LEFT",
    "\\revert Beam.grow-direction",
    "\\override Beam.beam-thickness = #0.4",
    "\\revert Beam.beam-thickness",
    "\\override Beam.concaveness = #0",
    "\\revert Beam.concaveness",
    "\\override Stem.stemlet-length = #0.75",
    "\\revert Stem.stemlet-length",
    "\\override Stem.french-beaming = ##t",
    "\\revert Stem.french-beaming",
    "\\override TupletBracket.bracket-visibility = ##t",
    "\\override TupletBracket.bracket-visibility = #'if-no-beam",
    "\\revert TupletBracket.bracket-visibility",
    "\\override TupletBracket.tuplet-slur = ##t",
    "\\revert TupletBracket.tuplet-slur",
    "\\override TupletBracket.max-slope-factor = #0.5",
    "\\revert TupletBracket.max-slope-factor",
    "\\override TupletBracket.span-all-note-heads = ##t",
    "\\revert TupletBracket.span-all-note-heads",
    "\\set tupletFullLength = ##t",
    "\\set tupletFullLength = ##f",
    "\\set subdivideBeams = ##t",
    "\\set subdivideBeams = ##f",
    "\\stemUp",
    "\\stemDown",
    "\\stemNeutral",
    "\\tupletUp",
    "\\tupletDown",
    "\\tupletNeutral",
    "\\clef bass",
    "\\clef treble",
    "\\clef alto",
]


class Gen:
    def __init__(self, seed):
        self.r = random.Random(seed)
        # The melody is a random walk over the steps of the scale; 28 is c'.
        self.step = 28
        self.beam_open = False

    def pick(self, items):
        return self.r.choice(items)

    def pitch(self, step=None):
        if step is None:
            kind = self.r.random()
            if kind < 0.70:
                self.step += self.r.randint(-2, 2)
            elif kind < 0.92:
                self.step += self.r.randint(-6, 6)
            else:
                self.step += self.pick([-14, -11, 11, 14])
            self.step = max(16, min(46, self.step))
            step = self.step
        octave = step // 7 - 3
        marks = "'" * octave if octave > 0 else "," * -octave
        return NAMES[step % 7] + self.pick(ACCIDENTALS) + marks

    def note(self, durations, in_grace=False):
        dur = self.pick(durations)
        kind = self.r.random()
        if kind < 0.09:
            text = f"r{dur}"
        elif kind < 0.11:
            text = f"s{dur}"
        elif kind < 0.20:
            low = self.pitch()
            high = self.pitch(self.step + self.pick([2, 3, 4, 7]))
            text = f"<{low} {high}>{dur}"
        else:
            text = f"{self.pitch()}{dur}"
        if not in_grace and not text.startswith(("r", "s")):
            text += self.pick(SCRIPTS)
        mark = self.r.random()
        if mark < 0.07 and not self.beam_open and not text.startswith("s"):
            self.beam_open = True
            text += "["
        elif mark < 0.22 and self.beam_open and not text.startswith("s"):
            self.beam_open = False
            text += "]"
        return text

    def group(self, depth, durations, in_grace=False):
        items = []
        for _ in range(self.r.randint(1, 6)):
            kind = self.r.random()
            if kind < 0.14 and depth < 2:
                inner = self.group(depth + 1, ["8", "16", "16", "8", "4"] if depth == 0 else ["16", "32", "8"], in_grace)
                items.append(f"\\tuplet {self.pick(TUPLETS)} {{ {inner} }}")
            elif kind < 0.19 and depth == 0 and not in_grace and not self.beam_open:
                inner = " ".join(self.note(["16", "16", "8", "32"], True) for _ in range(self.r.randint(1, 4)))
                if self.beam_open:
                    self.beam_open = False
                    inner += f" {self.pitch()}16]"
                items.append(f"\\grace {{ {inner} }}")
            elif kind < 0.25 and depth == 0 and not in_grace and not self.beam_open:
                items.append(self.pick(OVERRIDES))
            else:
                items.append(self.note(durations, in_grace))
        return " ".join(items)

    def voice(self, groups):
        self.beam_open = False
        items = [self.group(0, ["8", "8", "16", "16", "16", "32", "4", "8.", "16."]) for _ in range(groups)]
        if self.beam_open:
            self.beam_open = False
            items.append(f"{self.pitch()}8]")
        return " ".join(items)

    def score(self):
        self.step = self.r.randint(22, 36)
        prefix = f"\\time {self.pick(TIMES)} " if self.r.random() < 0.5 else ""
        kind = self.r.random()
        if kind < 0.15:
            upper = self.voice(self.r.randint(1, 3))
            self.step = self.r.randint(16, 26)
            lower = self.voice(self.r.randint(1, 3))
            return f"{{ {prefix}<< {{ {upper} }} \\\\ {{ {lower} }} >> }}"
        if kind < 0.25:
            notes = []
            staff = "up"
            for _ in range(self.r.randint(4, 12)):
                if self.r.random() < 0.4:
                    staff = "down" if staff == "up" else "up"
                    notes.append(f'\\change Staff = "{staff}"')
                    self.step = self.r.randint(16, 24) if staff == "down" else self.r.randint(28, 36)
                notes.append(f"{self.pitch()}{self.pick(['8', '8', '16', '16'])}")
            body = " ".join(notes)
            return (
                f'\\new PianoStaff << \\new Staff = "up" {{ {prefix}{body} }} '
                f'\\new Staff = "down" {{ \\clef bass {prefix}s1 }} >>'
            )
        return f"{{ {prefix}{self.voice(self.r.randint(1, 5))} }}"


def main():
    seed = int(sys.argv[1])
    count = int(sys.argv[2])
    gen = Gen(seed)
    print('\\version "2.26.0"')
    print("#(ly:set-option 'print-pages #f)")
    print('\\include "dump.ily"')
    print()
    print(f"%% Generated by scripts/typeset-fuzz.py {seed} {count}.")
    print("\\book {")
    for _ in range(count):
        print(f"  \\score {{ {gen.score()} }}")
    print("}")
    print("\\dump")


if __name__ == "__main__":
    main()
