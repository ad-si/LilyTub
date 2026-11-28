\version "2.26.0"
\score {
  {
    c'1 \mark \default d'1 \mark \default e'1 \mark "X" f'1 \mark 10 g'1 \mark \default a'1 |
    \sectionLabel "Coda" a'1 \segnoMark \default b'1 \codaMark \default c''1 \segnoMark 3 d''1 \codaMark 2 e''1 |
    \textMark "txt" f''1 \mark \markup { \bold "Bold" \italic "mark" } g''1 \segnoMark \default \mark \default a''1
  }
  \midi { }
}
