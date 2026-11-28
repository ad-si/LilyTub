\version "2.26.0"
\include "trace.ily"

%% \new and \context with and without ids.
\trace \layout { } \new Staff { c'4 d' }
\trace \layout { } \new Staff = "upper" \new Voice = "mel" { c'4 d' }
\trace \layout { } \context Staff = "a" { c'4 \context Staff = "a" { d'4 } \context Staff = "b" { e'4 } f'4 }
\trace \layout { } << \new Staff { c'4 d' } \new Staff { e'2 } >>
\trace \midi { } << \new Staff { c'4 d' } \new Staff { e'2 } >>
\trace \layout { } { \new Voice { c'4 } \new Voice { d'4 } \context Voice { e'4 } }
\trace \layout { } \new StaffGroup << \new Staff = "one" { c'1 } \new PianoStaff << \new Staff { d'1 } \new Staff { e'1 } >> >>
\trace \layout { } \new ChoirStaff << \new Staff \new Voice = "s" { c''2 } \new Lyrics \lyricmode { la2 } >>

%% \with blocks.
\trace \layout { } \new Staff \with { instrumentName = "Vl." \override NoteHead.color = #red \remove Clef_engraver \consists Span_arpeggio_engraver } { c'4 }
\trace \layout { } \new Voice \with { \accepts Staff \denies Voice \alias Staff autoBeaming = ##f \revert Stem.direction \unset fontSize } { c'4 }
\trace \midi { } \new Staff \with { midiInstrument = "flute" } { c'4 }
\trace \layout { } \new Staff \with { \override StaffSymbol.line-count = 3 \once \override Clef.color = #blue } << \new Voice \with { \voiceOne } { c'4 } \new Voice \with { \voiceTwo } { e4 } >>

%% \context Bottom, and contexts found above and below.
\trace \layout { } \context Bottom { c'4 d' }
\trace \layout { } \new Staff { \context Bottom = "x" { c'4 } \context Bottom { d'4 } \new Bottom { e'4 } }
\trace \layout { } \new Staff = "s" { c'4 \context Score { d'4 } \context Staff { e'4 } \context Voice = "v" { f'4 } \context Voice = "v" { g'4 } }
\trace \layout { } { c'4 \new Score { d'4 } }
\trace \layout { } \new Voice { c'4 \new Staff { d'4 } e'4 }

%% Contexts that cannot be created.
\trace \layout { } \new Staff { c'4 \new NoSuchContext { d'4 } \context NoSuchContext = "z" { e'4 } }
\trace \layout { } \new Lyrics { \new Staff { c'4 } }

%% A staff that ends early, and one that starts late.
\trace \layout { } << \new Staff { c'4 d' e' f' } \new Staff { g'4 } { s2 \new Staff { b'4 } } >>
\trace \layout { } \new Staff << { c'1 } \new Voice { e'4 } { s2 \new Voice = "late" { g'4 } } >>
\trace \midi { } << \new Staff { c'4 d' e' f' } \new Staff { g'4 } { s2 \new Staff { b'4 } } >>

%% \change Staff.
\trace \layout { } \new PianoStaff << \new Staff = "up" { c'4 \change Staff = "down" d4 e \change Staff = "up" f'4 } \new Staff = "down" { s1 } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" \new Voice { c'4 \change Staff = "down" d4 << { e4 } \new Voice { g4 } >> \change Staff = "nowhere" f'4 } \new Staff = "down" { s1 } >>
\trace \layout { } \new Staff = "up" { c'4 \change Staff = "up" d'4 \change Voice = "x" e'4 }
\trace \layout { } { \change Staff = "down" c'4 }
\trace \midi { } \new PianoStaff << \new Staff = "up" { c'4 \change Staff = "down" d4 } \new Staff = "down" { s2 } >>

%% \autoChange.
\trace \layout { } \new PianoStaff \autoChange { g4 a b c' d' c' b a }
\trace \layout { } \new PianoStaff << \new Staff = "up" { s1 } \new Staff = "down" { s1 } \autoChange { c4 e' r c } >>
\trace \layout { } \new PianoStaff \autoChange { << { c''4 d'' } \\ { c4 d } >> }

%% Other context types.
\trace \layout { } \new DrumStaff \drummode { bd4 sn <hh bd>8 r }
\trace \layout { } \new ChordNames \chordmode { c2:m7 g:sus4 }
\trace \layout { } \new FiguredBass \figuremode { <6 4>4 <7+>8 r }
\trace \layout { } \new TabStaff { c'4\2 <e g>4 }
\trace \layout { } \new RhythmicStaff { c'4 r8 c'8 }
\trace \layout { } << \new GrandStaff << \new Staff { c'4 } >> \new Devnull { d'4 } \new NullVoice { e'4 } >>
