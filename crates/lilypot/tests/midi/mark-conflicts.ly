\version "2.26.0"
\score {
  {
    c'1 \mark "A" \mark "B" d'1 \mark \default \mark 5 e'1 \mark 5 \mark \default f'1 \mark 3 \mark 4 g'1 |
    \segnoMark \default \segnoMark 2 a'1 \codaMark 4 \codaMark \default b'1 \sectionLabel "S" \segnoMark \default c''1 \codaMark \default \segnoMark \default d''1 |
    \mark \default \sectionLabel "both" e''1 \mark "A" \mark "A" f''1
  }
  \midi { }
}
