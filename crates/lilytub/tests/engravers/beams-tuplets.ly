\version "2.26.0"
\include "beam-engravers.ily"

#(set! engrave-steps #t)

%% Tuplet brackets and numbers; the context property the beam engravers read.
\engrave { \tuplet 3/2 { c'8 c' c' } c'4 }
\engrave { \tuplet 3/2 { c'4 c' c' } \tuplet 3/2 { c'4 c'8 } c'4 }
\engrave { \tuplet 3/2 { c'8 c' c' } \tuplet 3/2 { c'8 c' c' } \tuplet 5/4 { c'16 c' c' c' c' } \tuplet 6/4 { c'16 c' c' c' c' c' } }
\engrave { \tuplet 3/2 { c'8 \tuplet 3/2 { c'16 c' c' } c'8 } \tuplet 3/2 { \tuplet 5/4 { c'16 c' c' c' c' } c'8 } c'2 }
\engrave { \tuplet 3/2 { \tuplet 3/2 { \tuplet 3/2 { c'16 c' c' } c'8 } c'4 } c'2 r4 }
\engrave { \tuplet 3/2 { s8 c' s } \tuplet 3/2 { s8 s s } \tuplet 3/2 { r8 r r } \tuplet 3/2 { c'8 r c' } }
\engrave { \tuplet 3/2 { c'8 r c' } \tuplet 3/2 { r8 c' c' } \tuplet 3/2 { c'8 c' r } r4 }
\engrave { \tuplet 3/2 4 { c'8 c' c' c' c' c' } \tuplet 3/2 8 { c'16 c' c' c' c' c' } r4 }
\engrave { \tuplet 7/4 { c'16 c' c' c' c' c' c' } \tuplet 2/3 { c'8 c' } r4. }
\engrave { \time 6/8 \tuplet 2/3 { c'8 c' } \tuplet 4/3 { c'8 c' c' c' } \tuplet 4/6 { c'16 c' c' c' } \tuplet 2/3 { c'16 c' c' c' } }
\engrave { \tuplet 3/2 { c'8[ c' c'] } \tuplet 3/2 { c'8[ c'16 c' c'8] } \tuplet 3/2 { c'16[ c' c' } \tuplet 3/2 { c'16 c' c'] } r4 }
\engrave { \set subdivideBeams = ##t \tuplet 3/2 { c'16 c' c' } \tuplet 3/2 { c'16 c' c' } \tuplet 3/2 { c'32 c' c' c' c' c' } \tuplet 6/4 { c'32 c' c' c' c' c' } r2 }
\engrave { \set subdivideBeams = ##t \tuplet 3/2 { c'16[ c' c' } c'16 c' \tuplet 5/4 { c'32 c' c' c' c'] } r8 r2 }
\engrave { \tuplet 3/2 { c'16 c' c' c' c' c' c' c' c' c' c' c' } \tuplet 3/2 { c'16 c'8 c'16 c'8 } r4 }
\engrave { c'8 \tuplet 3/2 { c'16 c' c' } c'8 \tuplet 3/2 { c'16 c' c' } \tuplet 3/2 { c'8 c'16 } \tuplet 3/2 { c'16 c'8 } r4 }

%% Full-length tuplets.
\engrave { \set tupletFullLength = ##t \tuplet 3/2 { c'4 c' c' } \tuplet 3/2 { c'8 c' c' } r4 }
\engrave { \set tupletFullLength = ##t \set tupletFullLengthNote = ##t \tuplet 3/2 { c'4 c' c' } \tuplet 3/2 { c'4 c' c' } }
\engrave { \set tupletFullLengthNote = ##t \tuplet 3/2 { c'4 c' c' } \tuplet 3/2 { c'4 c' c' } }

%% Scripts, fingerings and string numbers inside tuplets go to the brackets.
\engrave { \tuplet 3/2 { c'8-> c'-1 c'\2 } \tuplet 3/2 { c'8-. \tuplet 3/2 { c'16-3 c'\f c'-> } c'8-- } c'4-> r4 }
\engrave { \tuplet 3/2 { c'8-1-.\2 c'\p c' } c'4-1 r2 }

%% Tuplets in polyphony, and events without a tuplet.
\engrave { << { \tuplet 3/2 { c''8 c'' c'' } c''4 } \\ { \tuplet 5/4 { c'16 c' c' c' c' } c'4 } >> r2 }
\engrave { \tuplet 3/2 { c'8 c' c' } \tuplet 3/2 { } c'4 r2 }
\engrave { \scaleDurations 2/3 { c'8 c' c' } c'8*2/3 c' c' r2 }
\engrave { \tweak TupletBracket.bracket-visibility ##t \tuplet 3/2 { c'8 c' c' } \once \omit TupletNumber \tuplet 3/2 { c'8 c' c' } r2 }
