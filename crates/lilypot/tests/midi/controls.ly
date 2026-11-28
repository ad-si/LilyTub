\version "2.26.0"
\score {
  {
    \set Staff.midiPanPosition = #-1 \set Staff.midiBalance = #0.25 c'4
    \set Staff.midiExpression = #0.7 \set Staff.midiReverbLevel = #1 d'4
    \set Staff.midiChorusLevel = #0.1 \set Staff.midiPanPosition = #2 e'4
    \set midiExpression = #0 \set Staff.midiBalance = #'left f'4 |
    \set Score.midiReverbLevel = #0.5 \set Staff.midiPanPosition = #RIGHT g'1
  }
  \midi { \context { \Staff midiBalance = #-0.5 midiChorusLevel = #0.25 } }
}
