\version "2.26.0"
\score {
  <<
    \new Staff = "one" \with { midiInstrument = "violin" } << \new Voice = "a" { c''2 d''2 } \new Voice = "b" { e'1 } >>
    \new Staff = "two" \with { midiInstrument = "cello" } { c1 }
    \new Staff = "three" \with { midiInstrument = "violin" } { g'2 \set Staff.midiInstrument = "flute" a'2 }
    \new Staff = "four" { e'1 }
    \new DrumStaff = "five" \drummode { bd2 sn2 }
  >>
  \midi {
    \context {
      \Score
      midiChannelMapping = #'instrument
    }
  }
}
