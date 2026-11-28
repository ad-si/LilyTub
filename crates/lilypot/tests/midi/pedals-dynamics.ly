\version "2.26.0"
\score {
  \new PianoStaff = "piano" <<
    \new Staff = "right" { c'2\sustainOn e'2 | g'1\sustainOff\unaCorda | c''1\treCorde }
    \new Dynamics = "middle" { s2\sustainOn s2\sustainOff | s1\p\< | s1\f }
    \new Staff = "left" { \clef bass c1\sostenutoOn | g,1\sostenutoOff | c1 }
  >>
  \midi { }
}
