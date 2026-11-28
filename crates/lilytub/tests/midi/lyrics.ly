\version "2.26.0"
\score {
  <<
    \new Staff = "song" \new Voice = "tune" { \mark \default c'4 d'4 \mark "Fine" e'2 }
    \new Lyrics = "words" \lyricsto "tune" { do re~mi fa }
  >>
  \midi { }
}
