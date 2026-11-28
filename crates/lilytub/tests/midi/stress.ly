\version "2.26.0"
\score {
  <<
    \new Staff = "plain" <<
      \new Voice = "a" { <f' c'>4 e'2 d'8 <c' e'>8 <g' d' f'>4 <d' f'>8. g'4 <g' d' f'>2 c'8 g'8 c'8 g'8. <f' c' e'>4 <g' d' f'>2 <e' g' d'>16 <d' f'>8. <d' f'>8 r8. <e' g' d'>4 e'16 <e' g' d'>4 d'8. c'8. g'16 <f' c'>16 <g' d' f'>4 <f' c'>4 <d' f' c'>8 g'16 r8 <e' g'>8. f'2 <f' c' e'>8 e'4 <c' e' g'>8. <e' g'>2 <g' d'>8 <e' g'>2 <c' e' g'>8. <f' c'>8. }
      \new Voice = "b" { c'4 f'16 <g' d' f'>4 <d' f'>8. g'2 <g' d' f'>4 c'8. d'8. <f' c' e'>8 <c' e'>8 g'8 <g' d' f'>4 g'4 <g' d'>16 c'2 g'8 <d' f' c'>4 r16 <f' c' e'>4 f'8 <c' e' g'>2 <g' d' f'>8 c'8 <c' e'>4 g'8 c'8. <g' d' f'>8 <f' c' e'>16 c'2 g'2 r8 r16 <g' d'>2 <c' e'>8 c'2 <g' d'>2 g'16 r16 <c' e'>4 <g' d'>4 }
      \new Voice = "c" { r8 d'2 <e' g'>8. d'16 f'2 e'2 g'2 r8. r8. <c' e'>8 <c' e' g'>2 d'4 e'2 <c' e' g'>8 d'2 <d' f'>16 r2 <d' f' c'>16 <f' c' e'>2 <e' g'>2 d'8. f'8. <f' c' e'>2 <f' c' e'>16 <c' e' g'>8. r4 c'8. <g' d'>8. <c' e' g'>2 <e' g'>8 e'16 <d' f'>16 <g' d' f'>2 f'2 g'8. <c' e' g'>8 <e' g'>8. <e' g' d'>16 r16 f'8. }
    >>
    \new Staff = "merged" \with { midiMergeUnisons = ##t } <<
      \new Voice = "a" { <f' c'>4 e'2 d'8 <c' e'>8 <g' d' f'>4 <d' f'>8. g'4 <g' d' f'>2 c'8 g'8 c'8 g'8. <f' c' e'>4 <g' d' f'>2 <e' g' d'>16 <d' f'>8. <d' f'>8 r8. <e' g' d'>4 e'16 <e' g' d'>4 d'8. c'8. g'16 <f' c'>16 <g' d' f'>4 <f' c'>4 <d' f' c'>8 g'16 r8 <e' g'>8. f'2 <f' c' e'>8 e'4 <c' e' g'>8. <e' g'>2 <g' d'>8 <e' g'>2 <c' e' g'>8. <f' c'>8. }
      \new Voice = "b" { c'4 f'16 <g' d' f'>4 <d' f'>8. g'2 <g' d' f'>4 c'8. d'8. <f' c' e'>8 <c' e'>8 g'8 <g' d' f'>4 g'4 <g' d'>16 c'2 g'8 <d' f' c'>4 r16 <f' c' e'>4 f'8 <c' e' g'>2 <g' d' f'>8 c'8 <c' e'>4 g'8 c'8. <g' d' f'>8 <f' c' e'>16 c'2 g'2 r8 r16 <g' d'>2 <c' e'>8 c'2 <g' d'>2 g'16 r16 <c' e'>4 <g' d'>4 }
      \new Voice = "c" { r8 d'2 <e' g'>8. d'16 f'2 e'2 g'2 r8. r8. <c' e'>8 <c' e' g'>2 d'4 e'2 <c' e' g'>8 d'2 <d' f'>16 r2 <d' f' c'>16 <f' c' e'>2 <e' g'>2 d'8. f'8. <f' c' e'>2 <f' c' e'>16 <c' e' g'>8. r4 c'8. <g' d'>8. <c' e' g'>2 <e' g'>8 e'16 <d' f'>16 <g' d' f'>2 f'2 g'8. <c' e' g'>8 <e' g'>8. <e' g' d'>16 r16 f'8. }
    >>
  >>
  \midi { }
}
