\version "2.26.0"
\score {
  {
    \set midiMinimumVolume = #0.3 \set midiMaximumVolume = #0.6 c'4\pp d'4\ff
    \unset midiMinimumVolume e'4\mf \set Staff.midiMaximumVolume = #0.2 f'4\f |
    g'1\< | a'1\! | \unset midiMaximumVolume \unset Staff.midiMaximumVolume b'2\ff\> c''2\ppp
  }
  \midi { }
}
