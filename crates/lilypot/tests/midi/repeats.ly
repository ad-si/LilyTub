\version "2.26.0"
\score {
  \unfoldRepeats { \repeat volta 2 { c'4 d'4 e'4 f'4 } \alternative { { g'1 } { c''1 } } \repeat percent 2 { c'2 d'2 } \repeat tremolo 4 { c'16 e'16 } \repeat unfold 2 { g'4 a'4 } \repeat segno 2 { b'2 \alternative { { c''2 } { d''2 } } } }
  \midi { }
}
