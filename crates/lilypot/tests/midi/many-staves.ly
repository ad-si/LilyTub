\version "2.26.0"
\score {
  <<
    \new Staff = "s01" \with { midiInstrument = "violin" } { c'1 }
    \new Staff = "s02" \with { midiInstrument = "viola" } { d'1 }
    \new Staff = "s03" \with { midiInstrument = "cello" } { e'1 }
    \new Staff = "s04" \with { midiInstrument = "contrabass" } { f'1 }
    \new Staff = "s05" \with { midiInstrument = "flute" } { g'1 }
    \new Staff = "s06" \with { midiInstrument = "oboe" } { a'1 }
    \new Staff = "s07" \with { midiInstrument = "clarinet" } { b'1 }
    \new Staff = "s08" \with { midiInstrument = "bassoon" } { c''1 }
    \new Staff = "s09" \with { midiInstrument = "french horn" } { d''1 }
    \new Staff = "s10" \with { midiInstrument = "trumpet" } { e''1 }
    \new Staff = "s11" \with { midiInstrument = "trombone" } { f''1 }
    \new Staff = "s12" \with { midiInstrument = "tuba" } { g''1 }
    \new Staff = "s13" \with { midiInstrument = "timpani" } { a''1 }
    \new Staff = "s14" \with { midiInstrument = "orchestral harp" } { b''1 }
    \new Staff = "s15" \with { midiInstrument = "celesta" } { c'1 }
    \new Staff = "s16" \with { midiInstrument = "glockenspiel" } { d'1 }
    \new Staff = "s17" \with { midiInstrument = "xylophone" } { e'1 }
    \new Staff = "s18" { f'1 }
    \new DrumStaff = "s19" \drummode { bd1 }
  >>
  \midi { }
}
