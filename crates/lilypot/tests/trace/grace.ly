\version "2.26.0"
\include "trace.ily"

%% Grace notes in the middle, at the start, at the end.
\trace \layout { } { c'4 \grace d'8 e'4 }
\trace \layout { } { \grace { c'16 d' } e'4 f' }
\trace \layout { } { c'4 \grace { d'16 e' } }
\trace \layout { } { \grace c'8 }
\trace \midi { } { c'4 \grace { d'16 e' } f'4 \grace g'8 a'4 }

%% Grace variants.
\trace \layout { } { \acciaccatura d'8 c'4 \appoggiatura { e'16 f' } g'4 \slashedGrace a'8 b'4 }
\trace \layout { } { \afterGrace c'2 { d'16 e' } f'2 }
\trace \layout { } { \afterGrace 15/16 c'1 d'8 e'1 }
\trace \midi { } { \afterGrace c'2 { d'16 e' } f'2 }

%% Consecutive graces, graces around zero-length music, nested graces.
\trace \layout { } { c'4 \grace d'8 \grace e'8 f'4 }
\trace \layout { } { c'4 \grace d'8 \bar "||" \grace e'8 \clef bass f4 }
\trace \layout { } { \grace { c'8 \grace d'16 e'8 } f'4 }
\trace \layout { } { c'4 \grace { } d'4 \grace s8 e'4 }
\trace \layout { } { \override Stem.direction = #UP \grace { \stemDown c'8 \stemNeutral } d'4 }

%% Graces in parallel music: time borrowed from other voices.
\trace \layout { } << { c'4 \grace d'8 e'4 } { g'4 a'4 } >>
\trace \layout { } << \new Staff { \grace { c'16 d' } e'4 f' } \new Staff { g'4 a' } >>
\trace \layout { } << \new Staff { \grace { c'16 d' } e'4 } \new Staff { \grace b'8 g'4 } >>
\trace \layout { } << \new Staff { c'4 \grace { d'16 e' f' } g'4 } \new Staff { a'4 \grace b'8 c''4 } >>
\trace \layout { } << { c'2 \grace d'8 e'2 } \\ { g4 g g g } >>
\trace \midi { } << \new Staff { c'4 \grace { d'16 e' f' } g'4 } \new Staff { a'8 a' \grace b'8 c''4 } >>

%% Grace notes before a new context, and inside \new.
\trace \layout { } { c'4 \grace d'8 \new Voice { e'4 } \new Staff { \grace f'8 g'4 } }
\trace \layout { } << { c'4 d' } \new Staff { s4 \grace e'8 f'4 } >>

%% Sequences that end with grace time followed by more music.
\trace \layout { } { { c'4 \grace d'8 } { e'4 } { \grace f'8 } g'4 }
\trace \layout { } { { c'4 { \grace d'8 } } { { \grace e'8 } f'4 } }
\trace \layout { } { c'4 { \grace { d'16 e' } \grace { f'16 } } << g'4 { \grace a'8 b'4 } >> }

%% Grace with partial and with simultaneous property changes.
\trace \layout { } { \partial 4 \grace c'8 d'4 e'1 }
\trace \layout { } { \grace { \set Staff.fontSize = -3 c'8 \unset Staff.fontSize } d'4 }
\trace \layout { } { c'4 \once \override NoteHead.color = #red \grace d'8 e'4 }

%% Grace time in chords and repeated graces at the same main moment.
\trace \layout { } { << c'4 \\ { \grace e'8 g'4 } >> \grace { a'16 } << b'4 \\ { \grace c''8 d''4 } >> }
