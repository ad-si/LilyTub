\version "2.26.0"
\include "trace.ily"

\trace \layout { } { \tuplet 3/2 { c'8 d' e' } f'4 }
\trace \midi { } { \tuplet 3/2 { c'8 d' e' } f'4 }
\trace \layout { } { \tuplet 3/2 4 { c'8 d' e' f' g' a' } b'4 }
\trace \layout { } { \tuplet 3/2 4 { c'8 d' e' f' g' } }
\trace \layout { } { \set tupletSpannerDuration = #1/4 \tuplet 3/2 { c'8 d' e' f' g' a' } \unset tupletSpannerDuration \tuplet 3/2 { c'8 d' e' f' g' a' } }
\trace \layout { } { \set Score.tupletSpannerDuration = #1/8 \tuplet 5/4 { c'16 d' e' f' g' } }
\trace \layout { } { \tuplet 3/2 { c'4 \tuplet 5/4 { d'16 e' f' g' a' } b'4 } }
\trace \layout { } { \tuplet 3/2 { } \tuplet 3/2 { c'4 } \times 2/3 { d'8 e' f' } }
\trace \layout { } { \tuplet 3/2 { \grace b8 c'8 d' e' } \tuplet 3/2 { c'8 \grace b8 d' e' } }
\trace \layout { } { \tuplet 3/2 { c'8 d' \new Voice { e'8 } } \tuplet 3/2 { \new Staff { c'8 d' e' } } f'4 }
\trace \layout { } { \tuplet 3/2 << { c'8 d' e' } \new Voice { g'4. } >> }
\trace \layout { } { \tweak TupletNumber.text "x" \tuplet 3/2 { c'8 d' e' } \tuplet 7/4 2 { c'8 d' e' f' g' a' b' c'' d'' e'' f'' g'' a'' b'' } }
\trace \layout { } << \tuplet 3/2 { c'4 d' e' } \new Staff { g'8 a' b' c'' } >>
\trace \layout { } { \scaleDurations 2/3 { c'8 d' e' } \tuplet 3/2 { c'8 r s } \tuplet 3/2 { \set Staff.fontSize = 1 c'4 } }
\trace \layout { } { \tuplet 3/2 { c'8 d' \set tupletSpannerDuration = #1/8 e' } \tuplet 3/2 4 { c'16 \skip 8. } }
