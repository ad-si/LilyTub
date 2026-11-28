\version "2.26.0"
\include "trace.ily"

\trace \layout { } \partCombine { c'4 d' e' f' } { c'4 b a g }
\trace \midi { } \partCombine { c'4 d' e' f' } { c'4 b a g }
\trace \layout { } \new Staff \partCombine { c''4 d'' e''2 } { c'4 d' e'2 }
\trace \layout { } \partCombine { c'2 r2 e'1 } { c'2 g2 R1 }
\trace \layout { } \partCombine { R1 c'4 d' e' f' R1 } { R1 R1 g1 }
\trace \layout { } \partCombine { c'4 d' } { e'4 }
\trace \layout { } \partCombine { c'8 d' e' f' g'2 } { c'4 c' e'2 }
\trace \layout { } \partCombine { \partCombineApart c'4 d' \partCombineChords e' f' \partCombineAutomatic g' a' } { c'4 d' e' f' g' a' }
\trace \layout { } \partCombine { \partCombineUnisono c'4 d' \partCombineSoloI e' f' \partCombineSoloII g' a' } { c'4 d' e' f' g' a' }
\trace \layout { } \partCombine #'(2 . 3) { c'4 f' } { a4 g' }
\trace \layout { } \partCombineUp { c''4 d'' } { c'4 b } 
\trace \layout { } << \new Staff \partCombine { c'1 } { e'1 } \new Staff \partCombineDown { g1 } { g1 } >>
\trace \layout { } \partCombine { c'4 \grace d'8 e'4 } { c'4 c'4 }
\trace \layout { } \partCombine { \time 3/4 c'2. \key g \major d'2. } { \time 3/4 a2. \key g \major b2. }
\trace \layout { } \partCombine { } { }
\trace \layout { } \partCombine { c'4( d') e'4-. f'\f } { c'4 r r c' }
\trace \layout { } { c'4 \partCombine { d'4 e' } { b4 c' } f'4 }
