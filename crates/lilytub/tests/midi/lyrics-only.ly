\version "2.26.0"
\score {
  \lyricmode { one4 two8 three~three8 four2 | \markup \bold five 1 | six2 -- "se ven"2 | _4 eight2. }
  \midi { \context { \Score \defaultchild Lyrics } }
}
