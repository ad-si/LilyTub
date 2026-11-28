\version "2.26.0"
\score {
  <<
    \new Staff = "flute" \with {
      midiInstrument = "flute"
      midiPanPosition = #-0.5
      midiReverbLevel = #0.3
    } {
      c''4 \set Staff.midiExpression = #0.5 d''4
      \set Staff.midiPanPosition = #1 \set Staff.midiChorusLevel = #1 \set Staff.midiBalance = #0 e''2
    }
    \new DrumStaff = "kit" \drummode { bd4 sn8 hh8 <bd hh>2 }
  >>
  \midi { }
}
