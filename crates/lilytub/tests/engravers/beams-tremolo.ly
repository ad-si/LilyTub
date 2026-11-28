\version "2.26.0"
\include "beam-engravers.ily"

#(set! engrave-steps #t)

%% Chord tremolos.
\engrave { \repeat tremolo 8 { c'16 e' } \repeat tremolo 4 { c'16 e' } \repeat tremolo 2 { c'16 e' } \repeat tremolo 2 { c'8 e' } }
\engrave { \repeat tremolo 4 { c'32 e' } \repeat tremolo 6 { c'16 e' } \repeat tremolo 12 { c'32 e' } r8 }
\engrave { \repeat tremolo 16 { c'32 e' } }
\engrave { \time 2/1 \repeat tremolo 32 { c'32 e' } }
\engrave { \repeat tremolo 4 { c'16 e' g' c'' } }
\engrave { \repeat tremolo 4 { <c' e'>16 <g' c''> } \repeat tremolo 4 { c'16 r } }
\engrave { \repeat tremolo 2 { c'4 e' } \repeat tremolo 4 c'8 \repeat tremolo 8 c'16 }
\engrave { \repeat tremolo 4 { c'16[ e'] } r2 }
\engrave { c'8 c' \repeat tremolo 2 { c'16 e' } c'8 c' r4 }
\engrave { \tuplet 3/2 { \repeat tremolo 2 { c'16 e' } c'8 } r2. }
\engrave { \grace { \repeat tremolo 2 { c'32 e' } } c'1 }
\engrave { \repeat tremolo 3 { c'16 e' } \repeat tremolo 5 { c'32 e' } r4 r4.. }
\engrave { \repeat tremolo 4 { c'16 s } \repeat tremolo 4 { s16 c' } }
