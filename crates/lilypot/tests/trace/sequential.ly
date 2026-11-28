\version "2.26.0"
\include "trace.ily"

%% Sequential and simultaneous music, chords, rests, skips.
\trace \layout { } { c'4 <e' g'>8-. r8 s4 \skip 4 R1 c'2.-> ~ c'4\f( d') }
\trace \midi { } { c'4 <e' g'>8-. r8 s4 \skip 4 R1 }

%% Nested sequences, empty music, zero-length music.
\trace \layout { } { { } c'4 { { d'4 } { } } << >> e'4 }
\trace \layout { } { }
\trace \layout { } << >>
\trace \layout { } { \bar "|" }
\trace \layout { } { c'4 \bar "|" \break d'4 \mark \default }

%% Simultaneous music of different lengths.
\trace \layout { } << { c'4 d' e' } { g'2 } { } b'1 >>
\trace \midi { } << c'4 { d'8 e' f' } >>

%% Polyphony.
\trace \layout { } { c'4 << { e'4 f' } \\ { c'2 } >> g'4 }
\trace \layout { } { << { e'4 f' } \\ { c'2 } \\ { g8 g g g } >> }
\trace \midi { } \new Staff { c'4 << { e'4 f' } \\ { c'2 } >> g'4 }

%% Relative, transposed and tagged music.
\trace \layout { } \relative { c'4 e g c \transpose c d { c,4 e } }
\trace \layout { } \keepWithTag #'a { c'4 \tag #'a d'4 \tag #'b e'4 \tag #'a { f'8 g' } }
\trace \layout { } \removeWithTag #'a { c'4 \tag #'a d'4 \tag #'b e'4 }

%% Articulations on single notes and on chords; post events.
\trace \layout { } { c'4-1\harmonic <c'-1 e'-3>4->\p c'8[ d'] c'4\trill~ c'4 }
\trace \midi { } { c'4-1\harmonic <c'-1 e'-3>4->\p c'8[ d'] }

%% Multi-measure rests and scaled durations.
\trace \layout { } { R1*3 c'4*2 r4*1/2 s1*0 \skip 2. }
\trace \layout { } { \compressMMRests { R1*4 } c'1 }
