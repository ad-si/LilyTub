\version "2.26.0"
\score {
  <<
    \new Staff = "song" { c'4 d'8( e'8) f'4 g'4~ | g'2 a'8[ b'8] c''4 | \autoBeamOff a'8[ b'8] c''2 r4 }
    \addlyrics { one two three four five six se -- ven }
    \addlyrics { un deux trois~quatre \markup \italic cinq six }
  >>
  \midi { }
}
