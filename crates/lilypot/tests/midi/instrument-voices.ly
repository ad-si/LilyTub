\version "2.26.0"
\score {
  {
    \key d \major c'4\mf \new Voice = "a" { d'4 } \new Voice = "b" { e'4 } \new Voice = "a" { f'4 } |
    \set Staff.midiInstrument = "oboe" g'4 \new Voice = "c" { a'4 } \set Staff.midiInstrument = "violin" \new Voice = "b" { b'4 } c''4 |
  }
  \midi {
    \context {
      \Score
      midiChannelMapping = #'instrument
    }
  }
}
