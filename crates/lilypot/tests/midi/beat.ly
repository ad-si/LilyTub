\version "2.26.0"
\score {
  { \time 3/4 c'4 d'4 e'4 | f'8 g'8 a'4. b'8 | \time 6/8 c''4. d''8 e''8 f''8 | r4 g''8~ g''4. | \set Timing.beatExtraVelocity = #40 \set Timing.barExtraVelocity = #-10 a'4. b'4. }
  \midi { \context { \Voice \consists Beat_performer } }
}
