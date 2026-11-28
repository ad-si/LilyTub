\version "2.26.0"
\include "beam-engravers.ily"

#(set! engrave-steps #t)

%% Grace notes: beamed by the grace engravers, and ignored by the others.
\engrave { \grace { c'16 d' } c'4 \grace { c'16 d' e' f' } c'8 c' c'2 }
\engrave { c'8 \grace { d'16 e' } c'8 c' \grace d'8 c' c'2 }
\engrave { \grace { c'16[ d'] } c'8[ \grace { d'16[ e' f'] } c'8] c'4 r2 }
\engrave { \grace c'8 c'4 \acciaccatura d'8 c'4 \appoggiatura { c'16 d' } c'2 }
\engrave { \grace { c'8 d' e'16 f' g'32 a' b' c'' } c'1 }
\engrave { \grace { c'16 r d' e' } c'4 \grace { c'16 d'8 e'16 } c'4 r2 }
\engrave { \grace { \tuplet 3/2 { c'16 d' e' } } c'4 \grace { \tuplet 3/2 { c'16[ d' e'] } } c'4 r2 }
\engrave { c'8 c' \grace { c'16 d' } \noBeam c'8 c' \grace { \noBeam c'16 d' e' } c'2 }
\engrave { \grace { c'16[ d' } c'4 r2. }
\engrave { \grace { c'16 d'] } c'4 r2. }
\engrave { c'8[ \grace { d'16 e' } c'8 \grace { d'16[ e'] } c'8 c'8] r2 }
\engrave { \autoBeamOff \grace { c'16 d' e' } c'8 c' \autoBeamOn \grace { c'16 d' e' } c'8 c' r2 }
\engrave { \afterGrace c'2 { d'16 e' } \afterGrace c'4 { d'16[ e'] } r4 }
\engrave { << { \grace { c''16 d'' } c''4 c''8 c'' } \\ { \grace { s8 } c'8 c' c'16 c' c' c' } >> r2 }
\engrave { \time 3/8 \partial 8 \grace { c'16 d' } c'8 c'8 c' c' }
\engrave { \grace { c'32 d' e' f' g' a' b' c'' d''16 e'' } c'1 }
\engrave { \set subdivideBeams = ##t \grace { c'32 d' e' f' g' a' b' c'' } c'1 }
