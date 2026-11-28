\version "2.26.0"
\score {
  {
    c'1~ | c'1~ | c'2 d'2~ |
    \set tieWaitForNote = ##t d'4~ e'4 d'2 | \unset tieWaitForNote
    <c' e' g'>1~ | <c' e' g'>2 <c'~ e'>2 | c'2 cis'4~ des'4 | c'4~ d'4 r2 |
    e'4~ r4 e'2 | f'2~ f'8-. g'4.~ | g'1
  }
  \midi { }
}
