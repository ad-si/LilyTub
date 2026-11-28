\version "2.26.0"
\header { title = "Two Staves" }
\score {
  <<
    \new Staff = "upper" \with { midiInstrument = "violin" } {
      \tempo 4 = 90
      c''4\p d''4\< e''4 f''4 |
      \tempo 4 = 120
      g''2\f e''2\> |
      c''1\pp |
    }
    \new Staff = "lower" \with { midiInstrument = "cello" } {
      \clef bass
      c2\mf g,2 |
      c4 e4 g4 e4 |
      c1 |
    }
  >>
  \midi { }
}
