\version "2.26.0"
\header { title = \markup { \bold "Big" \italic "Title" } composer = "Nobody" }
\score {
  { c'4 d'4 e'2 }
  \midi { }
}
\score {
  { g'1\ff }
  \header { midititle = "Second" }
  \midi { \tempo 4 = 200 }
}
\score {
  { a'2. r4 }
  \header { title = "Third" }
  \midi { }
}
