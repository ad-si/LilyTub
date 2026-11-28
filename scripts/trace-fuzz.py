#!/usr/bin/env python3
"""Generates random music for the trace tests (crates/lilytub/tests/trace).

    uv run --no-project python scripts/trace-fuzz.py SEED COUNT > FILE.ly

The output is a trace program of COUNT random music expressions that mix
the constructs the music iterators handle: sequences, parallel music,
grace notes, tuplets, repeats with alternatives, contexts, property
settings, staff changes, lyrics, part combining and quotes.  Record
LilyPond's trace of it with `scripts/parse-tests.sh record FILE.ly` and
compare with `scripts/parse-tests.sh diff FILE.ly`.

LilyPond itself fails on a few of the expressions this generates: when
interpretation stops inside a tuplet ("Moment is not increasing"), the
next garbage collection aborts with a failed assertion in
~Context_handle, anywhere in the rest of the file.  A `#(gc)` after each
\trace line shows which expression it is; delete that line.
"""

import random
import sys

PITCHES = ["c'", "d'", "e'", "f'", "g'", "a'", "b'", "c''", "g", "a", "b"]
DURATIONS = ["4", "4", "4", "8", "8", "16", "2", "4.", "8."]
ARTICULATIONS = ["", "", "", "", "-.", "->", "(", ")", "~", "\\f", "[", "]", "-1"]
STAFF_IDS = ["A", "B"]
VOICE_IDS = ["x", "y"]


class Gen:
    def __init__(self, seed):
        self.r = random.Random(seed)

    def pick(self, items):
        return self.r.choice(items)

    def note(self, dur=None):
        dur = dur or self.pick(DURATIONS)
        kind = self.r.random()
        if kind < 0.08:
            return f"r{dur}"
        if kind < 0.14:
            return f"s{dur}"
        if kind < 0.22:
            return f"<{self.pick(PITCHES)} {self.pick(PITCHES)}>{dur}{self.pick(ARTICULATIONS)}"
        return f"{self.pick(PITCHES)}{dur}{self.pick(ARTICULATIONS)}"

    def notes(self, lo=1, hi=4, dur=None):
        return " ".join(self.note(dur) for _ in range(self.r.randint(lo, hi)))

    def note_seq(self, lo=1, hi=4):
        return "{ " + self.notes(lo, hi) + " }"

    def grace(self):
        kind = self.r.random()
        body = self.note("8") if self.r.random() < 0.5 else "{ " + self.notes(1, 3, "16") + " }"
        if kind < 0.6:
            return f"\\grace {body}"
        if kind < 0.75:
            return f"\\acciaccatura {body}"
        if kind < 0.85:
            return f"\\appoggiatura {body}"
        if kind < 0.93:
            return f"\\afterGrace {self.pick(PITCHES)}{self.pick(['4', '2'])} {body}"
        return "\\grace { }"

    def alternatives(self, count, depth):
        style = self.r.random()
        if style < 0.5:
            # One alternative per volta.
            groups = [[i] for i in range(1, count + 1)]
        elif style < 0.8 and count > 2:
            groups = [list(range(1, count)), [count]]
        else:
            numbers = list(range(1, count + 1))
            self.r.shuffle(numbers)
            cut = self.r.randint(1, count)
            groups = [g for g in (numbers[:cut], numbers[cut:]) if g]
        parts = []
        for g in groups:
            nums = ",".join(str(n) for n in g)
            parts.append(f"\\volta {nums} {self.seq(depth + 1, 0, 2)}")
        return "\\alternative { " + " ".join(parts) + " }"

    def repeat(self, depth):
        kind = self.r.random()
        if kind < 0.45:
            style = self.pick(["volta", "volta", "segno"])
            count = self.r.randint(1, 4)
            body = [self.music(depth + 1) for _ in range(self.r.randint(0, 2))]
            where = self.r.random()
            if where < 0.5 and count > 1:
                body.append(self.alternatives(count, depth))
            elif where < 0.6 and count > 1:
                body.insert(0, self.alternatives(count, depth))
            elif where < 0.7:
                body.append(f"\\volta {self.r.randint(1, count)} {self.note()}")
            return f"\\repeat {style} {count} {{ " + " ".join(body) + " }"
        if kind < 0.65:
            return f"\\repeat percent {self.r.randint(1, 4)} {{ {self.notes(1, 4)} }}"
        if kind < 0.85:
            count = self.r.randint(0, 3)
            if self.r.random() < 0.3 and count > 1:
                return f"\\repeat unfold {count} {{ {self.note()} {self.alternatives(count, depth)} }}"
            return f"\\repeat unfold {count} {self.seq(depth + 1, 1, 2)}"
        if self.r.random() < 0.5:
            return f"\\repeat tremolo {self.pick([2, 4, 8])} {{ {self.pick(PITCHES)}16 {self.pick(PITCHES)}16 }}"
        return f"\\repeat tremolo {self.pick([2, 4])} {self.pick(PITCHES)}16"

    def tuplet(self, depth):
        frac = self.pick(["3/2", "3/2", "5/4", "2/3"])
        span = self.pick(["", "", " 4", " 8"])
        body = self.seq(depth + 1, 1, 4) if self.r.random() < 0.4 else self.note_seq(2, 5)
        return f"\\tuplet {frac}{span} {body}"

    def context(self, depth):
        kind = self.r.random()
        inner = self.music(depth + 1)
        # A property setting is not music a context specification accepts.
        if not inner.startswith(("{", "<<")) and (inner.startswith("\\") or self.r.random() < 0.3):
            inner = "{ " + inner + " }"
        if kind < 0.2:
            return f"\\new Staff {inner}"
        if kind < 0.4:
            return f"\\new Voice {inner}"
        if kind < 0.55:
            return f'\\context Staff = "{self.pick(STAFF_IDS)}" {inner}'
        if kind < 0.75:
            return f'\\context Voice = "{self.pick(VOICE_IDS)}" {inner}'
        if kind < 0.85:
            return f'\\new Staff = "{self.pick(STAFF_IDS)}" \\with {{ instrumentName = "i" }} {inner}'
        if kind < 0.93:
            return f"\\context Bottom {inner}"
        return f"\\new StaffGroup {inner}"

    def prop(self):
        return self.pick(
            [
                '\\set Staff.instrumentName = "n"',
                "\\unset Staff.instrumentName",
                "\\once \\set fontSize = 2",
                "\\set tupletSpannerDuration = #1/4",
                "\\unset tupletSpannerDuration",
                "\\override NoteHead.color = #red",
                "\\once \\override Staff.Stem.direction = #UP",
                "\\revert NoteHead.color",
                "\\time 3/4",
                "\\partial 8",
                "\\key g \\major",
                "\\clef bass",
                '\\bar "||"',
                "\\fine",
                "\\melisma",
                "\\melismaEnd",
                "\\set Timing.timing = ##t",
                "\\set Timing.measureLength = #1/2",
                "\\set Score.alternativeRestores = #'(measureLength fontSize instrumentName)",
                '\\set associatedVoice = "y"',
                f'\\change Staff = "{self.pick(STAFF_IDS)}"',
                f'\\change Staff = "{self.pick(STAFF_IDS)}"',
                "\\applyContext #(lambda (c) (format #t \"at ~a in ~a\\n\" (ly:context-current-moment c) (trace-value c)))",
            ]
        )

    def special(self, depth):
        kind = self.r.random()
        if kind < 0.25:
            # Lyrics always come with music of definite length next to
            # them: on their own they have none, interpretation stops
            # early, and LilyPond then fails an assertion when it collects
            # an iterator that was not finished (e.g. of a tuplet).
            voice = self.pick(VOICE_IDS)
            melody = self.seq(depth + 1, 1, 4)
            return f'<< \\context Voice = "{voice}" {melody} {self.lyrics(voice)} >>'
        if kind < 0.45:
            return f"\\partCombine {self.note_seq(1, 4)} {self.note_seq(1, 4)}"
        if kind < 0.6:
            return f'\\quoteDuring "flute" {{ s{self.pick(["4", "2", "1"])} }}'
        if kind < 0.7:
            return f'\\cueDuring "flute" #UP {{ r{self.pick(["4", "2"])} }}'
        if kind < 0.85:
            return f"\\autoChange {self.note_seq(1, 5)}"
        return f"\\new Staff {self.note_seq(1, 3)} \\addlyrics {{ {self.pick(['a', 'a b', 'a b c d'])} }}"

    def lyrics(self, voice):
        words = " ".join(self.pick(["la", "li", "lu", "_", "la --", "lo __"]) for _ in range(self.r.randint(0, 5)))
        return f'\\new Lyrics \\lyricsto "{voice}" {{ {words} }}'

    def seq(self, depth, lo=0, hi=4):
        return "{ " + " ".join(self.music(depth + 1) for _ in range(self.r.randint(lo, hi))) + " }"

    def music(self, depth):
        if depth >= 4:
            return self.note()
        kind = self.r.random()
        if kind < 0.3:
            return self.note()
        if kind < 0.42:
            return self.seq(depth)
        if kind < 0.52:
            parts = [self.music(depth + 1) for _ in range(self.r.randint(1, 3))]
            if self.r.random() < 0.15:
                parts.append(self.lyrics(self.pick(VOICE_IDS)))
            return "<< " + " ".join(parts) + " >>"
        if kind < 0.56:
            return f"<< {self.seq(depth + 1, 1, 3)} \\\\ {self.seq(depth + 1, 1, 3)} >>"
        if kind < 0.66:
            return self.grace()
        if kind < 0.73:
            return self.tuplet(depth)
        if kind < 0.82:
            return self.repeat(depth)
        if kind < 0.89:
            return self.context(depth)
        if kind < 0.95:
            return self.prop()
        return self.special(depth)

    def top(self):
        output = self.pick(["\\layout { }", "\\layout { }", "\\midi { }"])
        return f"\\trace {output} {self.seq(0, 1, 5)}"


def main():
    seed, count = int(sys.argv[1]), int(sys.argv[2])
    gen = Gen(seed)
    print('\\version "2.26.0"')
    print('\\include "trace.ily"')
    print(f"%% Generated by scripts/trace-fuzz.py {seed} {count}.")
    print()
    print("\\addQuote \"flute\" \\relative { c''4 d8 e f4-. g( | a2) \\grace b8 c4 r }")
    print("#(set! trace-properties '(instrumentName fontSize tupletSpannerDuration measureLength melismaBusy associatedVoice associatedVoiceContext))")
    print()
    for _ in range(count):
        print(gen.top())


if __name__ == "__main__":
    main()
