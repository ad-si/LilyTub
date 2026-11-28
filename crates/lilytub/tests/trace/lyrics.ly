\version "2.26.0"
\include "trace.ily"

%% \addlyrics and \lyricsto.
\trace \layout { } { c'4 d' e' f' } \addlyrics { one two three four }
\trace \layout { } << \new Voice = "v" { c'4 d'2 e'4 } \new Lyrics \lyricsto "v" { la -- la __ la } >>
\trace \midi { } << \new Voice = "v" { c'4 d'2 e'4 } \new Lyrics \lyricsto "v" { la -- la __ la } >>
\trace \layout { } \new Staff << \new Voice = "v" { c'4 d' } \new Lyrics = "words" \lyricsto "v" { a b } >>

%% Fewer and more syllables than notes; rests and skips in the melody.
\trace \layout { } << \new Voice = "v" { c'4 d' e' f' } \new Lyrics \lyricsto "v" { a b } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 r d' s e' } \new Lyrics \lyricsto "v" { a b c } >>
\trace \layout { } << \new Voice = "v" { r4 c'4 <d' f'> R1 e'4 } \new Lyrics \lyricsto "v" { a _ c \skip 4 } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics \lyricsto "v" { } >>
\trace \layout { } << \new Voice = "v" { } \new Lyrics \lyricsto "v" { a } >>

%% Melismata.
\trace \layout { } << \new Voice = "v" { c'4 \melisma d' e' \melismaEnd f' } \new Lyrics \lyricsto "v" { a b c } >>
\trace \layout { } << \new Voice = "v" { c'4 \melisma d' e' \melismaEnd f' } \new Lyrics \with { ignoreMelismata = ##t } \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 \set slurMelismaBusy = ##t d' e' \unset slurMelismaBusy f' \set Staff.tieMelismaBusy = ##t g' \unset Staff.tieMelismaBusy a' } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 \melisma d' \set melismaBusyProperties = #'() e' f' } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4( d') e'8[ f'] g'4~ g' } \new Lyrics \lyricsto "v" { a b c d e f } >>
\trace \layout { } << \new Voice = "v" { c'4 d' e' f' } \new Lyrics \lyricsto "v" { a \set ignoreMelismata = ##t b \unset ignoreMelismata c } >>

%% Voices that do not exist (yet).
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics \lyricsto "nobody" { a b } >>
\trace \layout { } << \new Lyrics \lyricsto "v" { a b } \new Voice = "v" { c'4 d' } >>
\trace \layout { } << \new Lyrics \lyricsto "late" { a b } { c'2 \new Voice = "late" { d'4 e' } } >>
\trace \layout { } << \new Staff { c'2 \context Voice = "late" { d'4 e' } } \new Lyrics \lyricsto "late" { a b } >>
\trace \layout { } << \new Lyrics \lyricsto "v" { a b } >>
\trace \layout { } \new Lyrics \lyricsto "v" { a b }
\trace \layout { } \lyricsto "v" { a b }

%% The melody ends, or leaves its context, before the lyrics do.
\trace \layout { } << { \new Voice = "v" { c'4 d' } e'4 f'4 } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } \new Staff << { \new Voice = "v" { c'4 d' } \new Voice = "v" { e'4 f'4 } } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics \lyricsto "v" { a b c d } { s1 } >>
\trace \layout { } { << \new Voice = "v" { c'4 d' } \new Lyrics \lyricsto "v" { a b c d } >> e'4 }
\trace \layout { } \new Voice = "blah" { << \context Voice = "blah" { c'4 d' } \addlyrics { oh no } >> e'4 f'4 }

%% associatedVoice.
\trace \layout { } << \new Voice = "one" { c'4 d'2 e'4 } \new Voice = "two" { g4 a b c' } \new Lyrics \lyricsto "one" { a \set associatedVoice = "two" b c \set associatedVoice = "one" d } >>
\trace \layout { } << \new Voice = "one" { c'4 d'2 e'4 } \new Staff = "two" { g4 a b c' } \new Lyrics \with { associatedVoice = "two" associatedVoiceType = #'Staff } \lyricsto "one" { a b c d } >>
\trace \layout { } << \new Voice = "one" { c'4 d' } \new Lyrics \lyricsto "one" { a \set associatedVoice = "nobody" b c } >>
\trace \layout { } << \new Staff = "s" { c'4 d'2 e'4 } \new Lyrics \lyricsto Staff = "s" { a b c } >>
\trace \layout { } << \new Voice = "one" { c'4 d' } \new Lyrics \lyricsto "one" { a \applyContext #(lambda (c) (format #t "voice context: ~a\n" (trace-value (ly:context-property c 'associatedVoiceContext)))) b } >>

%% Grace notes in the melody.
\trace \layout { } << \new Voice = "v" { c'4 \grace d'8 e'4 \grace { f'16 g' } a'4 } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 \grace d'8 e'4 \grace { f'16 g' } a'4 } \new Lyrics \with { includeGraceNotes = ##t } \lyricsto "v" { a b c d e f } >>
\trace \layout { } << \new Voice = "v" { \grace d'8 e'4 f' } \new Lyrics \lyricsto "v" { a b c } >>
\trace \layout { } << \new Voice = "v" { c'4 \grace d'8 } \new Lyrics \lyricsto "v" { a b c } >>

%% Several lines of lyrics; lyrics in other contexts.
\trace \layout { } { c'4 d' } \addlyrics { a b } \addlyrics { c d } \addlyrics { e }
\trace \layout { } \new Staff << \new Voice = "v" { c'4 d' } \lyricsto "v" { a b } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics = "l" { s2 } \context Lyrics = "l" \lyricsto "v" { a b } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Devnull { #(make-music 'LyricCombineMusic 'element (make-music 'LyricEvent 'text "x" 'duration (ly:make-duration 2)) 'associated-context "v") } >>
\trace \layout { } << \new Voice = "v" { c'4 d' } \new Lyrics { #(make-music 'LyricCombineMusic 'element #{ \lyricmode { a b } #} 'associated-context "v" 'associated-context-type 'Staff) } >>

%% Repeats and \fine in the melody and in the lyrics.
\trace \layout { } << \new Voice = "v" { \repeat volta 2 { c'4 d' \alternative { \volta 1 { e'4 } \volta 2 { f'4 } } } \fine } \new Lyrics \lyricsto "v" { a b c d } >>
\trace \layout { } << \new Voice = "v" { c'4 d' e' f' g' } \new Lyrics \lyricsto "v" { \repeat volta 2 { a b \alternative { \volta 1 { c } \volta 2 { d } } } \fine e } >>
\trace \layout { } << \new Voice = "v" { \repeat segno 2 { c'4 d' } \repeat percent 2 { e'4 } } \new Lyrics \lyricsto "v" { a \repeat segno 2 { b } \repeat unfold 2 { c } } >>

%% The melody changes staff; lyrics on a moved voice.
\trace \layout { } \new PianoStaff << \new Staff = "up" \new Voice = "v" { c'4 \change Staff = "down" d'4 e' } \new Lyrics \lyricsto "v" { a b c } \new Staff = "down" { s2. } >>
\trace \layout { } \new PianoStaff << \new Staff = "up" << \new Voice = "v" { c'4 d'4 e' } \new Lyrics \lyricsto "v" { a \change Staff = "down" b c } >> \new Staff = "down" { s2. } >>

%% Lyrics without \lyricsto; durations of their own.
\trace \layout { } << { c'4 d' } \new Lyrics \lyricmode { a4 b8 c } >>
\trace \layout { } \new Lyrics \lyricmode { a2 \markup { x } 4 "long word"4 }
