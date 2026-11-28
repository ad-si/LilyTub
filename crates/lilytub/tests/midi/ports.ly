\version "2.26.0"
\score {
  <<
    \new Staff = "one" << \new Voice = "a" { c'2 d'2 } \new Voice = "b" { e'1 } >>
    \new Staff = "two" { g'1 }
  >>
  \midi {
    \context {
      \Score
      midiChannelMapping = #'voice
    }
  }
}
