\version "2.26.0"
\include "trace.ily"

%% \repeat volta without and with alternatives.
\trace \layout { } { \repeat volta 2 { c'4 d' } e'2 }
\trace \layout { } { \repeat volta 3 { c'4 } \alternative { { d'4 } { e'4 } } f'4 }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } } f'4 }
\trace \layout { } { \repeat volta 4 { c'4 \alternative { \volta 1,2 { d'4 } \volta 3 { e'4 } \volta 4 { f'4 } } } }
\trace \midi { } { \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } } f'4 }
\trace \layout { } { \repeat volta 2 { c'4 d' } \repeat volta 2 { e'2 } }
\trace \layout { } { \repeat volta 1 { c'4 } \repeat volta 0 { d'4 } }
\trace \layout { } { \repeat volta 2 { } \repeat volta 2 { \grace c'8 } d'4 }

%% Alternatives that are not at the end, out of order, or incomplete.
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } f'4 } }
\trace \layout { } { \repeat volta 2 { \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } f'4 } }
\trace \layout { } { \repeat volta 3 { c'4 \alternative { \volta 2 { d'4 } \volta 1,3 { e'4 } } } }
\trace \layout { } { \repeat volta 3 { c'4 \alternative { \volta 1,2,3 { d'4 } } } }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { { d'4 } { e'4 } } } }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } { e'4 } } } }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { } \volta 2 { e'4 } } } }

%% \volta outside of \alternative, \unfolded, nested repeats.
\trace \layout { } { \repeat volta 2 { c'4 \volta 2 d'4 \volta 1 { e'4 } \unfolded { f'4 } } }
\trace \layout { } { \repeat volta 2 { c'4 \repeat volta 2 { d'4 } e'4 } }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { \repeat volta 2 { d'4 \alternative { \volta 1 { e'8 } \volta 2 { f'8 } } } } \volta 2 { g'4 } } } }
\trace \layout { } { \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 \alternative { \volta 1 { e'8 } } } \volta 2 { g'4 \alternative { \volta 2 { a'8 } } } } } }
\trace \layout { } { \alternative { \volta 1 { c'4 } \volta 2 { d'4 } } e'4 }
\trace \layout { } { \unfoldRepeats \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } } }

%% Context properties restored between alternatives.
\trace \layout { } { \set Timing.timing = ##t \set Timing.measurePosition = #(ly:make-moment 1/4) \set Score.alternativeRestores = #'(measurePosition measureLength lastChord) \set Timing.measureLength = #1 \repeat volta 2 { c'4 \alternative { \volta 1 { \set Timing.measurePosition = #(ly:make-moment 3/4) \set Timing.measureLength = #3/4 d'4 \applyContext #(lambda (c) (format #t "in 1: ~a ~a\n" (ly:context-property c 'measurePosition) (ly:context-property c 'measureLength))) } \volta 2 { \applyContext #(lambda (c) (format #t "in 2: ~a ~a\n" (ly:context-property c 'measurePosition) (ly:context-property c 'measureLength))) e'4 } } } }
\trace \layout { } { \set Score.alternativeRestores = #'(measurePosition) \set Timing.measurePosition = #(ly:make-moment 1/4) \repeat volta 2 { c'4 \alternative { \volta 1 { \set Timing.measurePosition = #(ly:make-moment 3/4) d'4 } \volta 2 { \applyContext #(lambda (c) (format #t "untimed: ~a\n" (ly:context-property c 'measurePosition))) e'4 } } } }
\trace \layout { } { \set Timing.timing = ##t \set Score.alternativeRestores = #'(measurePosition) \set Timing.measurePosition = #(ly:make-moment 1/4) \repeat volta 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { \grace { \applyContext #(lambda (c) (format #t "grace: ~a\n" (ly:context-property c 'measurePosition))) f'8 } e'4 } } } }

%% \repeat segno.
\trace \layout { } { \repeat segno 2 { c'4 d' } e'2 }
\trace \layout { } { c'4 \repeat segno 2 { d'4 \alternative { \volta 1 { e'4 } \volta 2 { f'4 } } } g'4 }
\trace \layout { } { \repeat segno 3 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } \volta 3 { } } } }
\trace \layout { } { \repeat segno 2 { \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } c'4 } }
\trace \layout { } { \repeat segno 2 { c'4 \alternative { \volta 1 { d'4 \alternative { \volta 1 { e'8 } } } \volta 2 { g'4 } } } }
\trace \layout { } { \repeat segno 1 { c'4 \alternative { \volta 1 { d'4 } } } \repeat segno 2 { c'4 \alternative { \volta 2 { d'4 } \volta 1 { e'4 } } } }
\trace \midi { } { \repeat segno 2 { c'4 \alternative { \volta 1 { e'4 } \volta 2 { f'4 } } } }
\trace \layout { } { \repeat segno 2 { c'4 \volta 1 d'4 } \repeat segno 2 { c'4 \repeat volta 2 { e'4 } } }

%% \fine, also in repeats.
\trace \layout { } { c'4 \fine d'4 \repeat volta 2 { e'4 \fine f'4 } \repeat segno 2 { g'4 \volta 2 \fine a'4 } \fine }
\trace \midi { } { c'4 \fine d'4 }

%% \repeat percent.
\trace \layout { } { \repeat percent 3 { c'4 d' e' f' } }
\trace \layout { } { \repeat percent 2 { c'1 d'1 } }
\trace \layout { } { \repeat percent 4 { c'4 } \repeat percent 3 { d'8 e'16 f' } \repeat percent 2 { g'32 a' b' c'' } }
\trace \layout { } { \time 3/4 \set Timing.measureLength = #3/4 \repeat percent 2 { c'2. } \repeat percent 2 { d'2. e'2. } }
\trace \layout { } { \repeat percent 1 { c'4 } \repeat percent 0 { d'4 } e'4 }
\trace \midi { } { \repeat percent 3 { c'4 d' e' f' } }
\trace \layout { } << \repeat percent 2 { c'1 } \new Staff \repeat percent 4 { e'4 g' } >>
\trace \layout { } { \repeat percent 2 { \grace b8 c'1 } }

%% \repeat tremolo.
\trace \layout { } { \repeat tremolo 8 { c'16 d' } \repeat tremolo 4 c'16 e'2 }
\trace \layout { } { \repeat tremolo 6 { c'16 d' } \repeat tremolo 2 { e'32 f' } c'4:16 d'2:32 }
\trace \midi { } { \repeat tremolo 8 { c'16 d' } \repeat tremolo 4 c'16 }

%% \repeat unfold.
\trace \layout { } { \repeat unfold 2 { c'4 d' } \repeat unfold 3 { e'8 \alternative { { f'8 } { g'8 } } } }
\trace \layout { } { \repeat unfold 2 { c'4 \alternative { \volta 1 { d'4 } \volta 2 { e'4 } } } \repeat unfold 0 { a'4 } }
