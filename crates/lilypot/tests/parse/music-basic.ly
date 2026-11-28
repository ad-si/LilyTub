\version "2.26.0"

show = #(define-void-function (m) (ly:music?) (display-scheme-music m) (newline))
showLy = #(define-void-function (m) (ly:music?) (display-lily-music m) (newline))

\show { c'4 d'8. e'16 f'2 }
\show \relative c' { c4 e g c | b,2 r }
\show { <c' e' g'>4 <d' f'>8-- r8 s4 R1 }
\show { c'4( d') e'\( f'\) g'[ a'] ~ a' }
\show { c'4\f d'\< e'\! f'\> g'\pp }
\show { c'4-1 d'-> e'^\markup { "hi" } f'_"lo" g'-\tenuto }
\show { \time 3/4 \key d \major \clef bass c4 d e }
\show { \tuplet 3/2 { c'8 d' e' } \grace d'16 c'4 \acciaccatura e'8 d'4 }
\show { \repeat volta 2 { c'4 d' } \alternative { { e'4 } { f'4 } } }
\show { \repeat unfold 3 c'8 \repeat percent 2 { d'4 } \repeat tremolo 4 { c'16 e' } }
\show { c'4*2/3 d'\breve e'\longa f'1*3 g'4.. }
\show { cis'4 ees' fisis' geses' aih' beh' c'! d'? }
\show << { c'4 d' } \\ { e4 f } >>
\show \new Staff \with { instrumentName = "Vln" \remove Clef_engraver } { c'4 }
\show \context Voice = "one" { \override NoteHead.color = #red c'4 \revert NoteHead.color \once \set Staff.fontSize = #-2 d' }
\show { \tempo 4 = 120 c'4 \tempo "Allegro" 2. = 60-72 d' \mark \default \bar "||" }
\show { c'4:16 d'8:32 \transpose c d { e'4 } \absolute { f''4 } }
\show \chordmode { c1 d:m7 e:maj7/gis f:sus4 g:7.9- }
\show \lyricmode { Hel -- lo __ world "quo ted" \skip 4 la4 la8 }
\show \drummode { bd4 sn8 hh hh <bd sn>4 }
\show \figuremode { <6 4>4 <7+ 5->2 <_ 3!>4 }
\show \notemode { c'4\rest d'\2 e'\harmonic <c' e'\3>4 }
\show { \partial 4 c'4 | \cadenzaOn d'1 \cadenzaOff \stemUp e'4 \voiceOne f' }
\show { c'4\startTrillSpan d'\stopTrillSpan e'\sustainOn f'\sustainOff \ottava #1 g'' }
\show { c'4\laissezVibrer d'\glissando e' \afterGrace f'2 { g'16 } \breathe }
\showLy \relative c'' { \time 6/8 c4.~ c8 d-. e-> | <c e g>2.\fermata \bar "|." }
\showLy { \tuplet 3/2 4 { c'8 d' e' f' g' a' } \new Voice = "x" { \voiceTwo c4 } }
\show { \timeAbbrev #'((3 1 8) (2 4)) c'4 \timeAbbrev 3,2,8 d'4 \timeAbbrev #'((2 4) (5 32)) e'4 }
