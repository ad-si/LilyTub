\version "2.26.0"
\score {
  <<
    \new Staff = "plain" << { c'2 e'4 g'4 | c''1 } \\ { c'4 e'2 g'8 g'8 | c''2 c''2 } >>
    \new Staff = "merged" \with { midiMergeUnisons = ##t } << { c'2 e'4 g'4 | c''1 } \\ { c'4 e'2 g'8 g'8 | c''2 c''2 } >>
  >>
  \midi { }
}
