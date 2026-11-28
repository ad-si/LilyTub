\version "2.26.0"
\score {
  {
    \set Staff.midiInstrument = "violin" c'2\mf d'2 |
    \set Staff.midiInstrument = "trumpet" e'2\f f'2 |
    \set Staff.midiInstrument = "no such instrument" g'1 |
    \set Staff.midiInstrument = "drums" c'2 \set Staff.midiInstrument = "flute" c'2\p |
  }
  \midi { }
}
