\version "2.26.0"
#(ly:set-option 'print-pages #f)
\include "dump.ily"

\book {
  %% Tuplet brackets and numbers.
  \score { { \tuplet 3/2 { c'4 d' e' } \tuplet 3/2 { c''4 b' a' } \tuplet 3/2 { c'8 d' e' } \tuplet 3/2 { c''8 b' a' } } }
  \score { { \tuplet 3/2 { c'4 d'8 } \tuplet 3/2 { e'8 f'4 } \tuplet 3/2 { r8 c'' c'' } \tuplet 3/2 { c'8 r c' } } }
  \score { { \tuplet 5/4 { c'16 d' e' f' g' } \tuplet 6/4 { c''16 b' a' g' f' e' } \tuplet 7/4 { c'16 e' g' c'' g' e' c' } r4 } }
  \score { { \tuplet 3/2 { c'8 \tuplet 3/2 { d'16 e' f' } g'8 } \tuplet 3/2 { \tuplet 3/2 { c''8 b' a' } g'4 } r4 } }
  \score { { \tuplet 3/2 { c'4 c''' c' } \tuplet 3/2 { c'''4 c' c''' } } }
  \score { { \tuplet 3/2 { c'8 c''' c' } \tuplet 3/2 { c'''8 c' c''' } \tuplet 3/2 { g8 g''' g } r4 } }
  \score { { \tuplet 3/2 { c'8[ d'] e' } \tuplet 3/2 { c'8 d'[ e'] } \tuplet 3/2 { c'8[ d' e' } \tuplet 3/2 { f'8 g' a'] } } }
  \score { { \tuplet 3/2 { c'4-> d'-. e'-^ } \tuplet 3/2 { c''4-> b'-. a'-^ } \tuplet 3/2 { c'4\f d'-1 e' } r4 } }
  \score { { \override TupletBracket.bracket-visibility = ##t \tuplet 3/2 { c'8 d' e' } \override TupletBracket.bracket-visibility = ##f \tuplet 3/2 { c'4 d' e' } \override TupletBracket.bracket-visibility = #'if-no-beam \tuplet 3/2 { c'8 d' e' } r4 } }
  \score { { \tupletUp \tuplet 3/2 { c'8 d' e' } \tupletDown \tuplet 3/2 { c''8 b' a' } \tupletNeutral \override TupletBracket.tuplet-slur = ##t \tuplet 3/2 { c'4 d' e' } } }
  \score { { \set tupletFullLength = ##t \tuplet 3/2 { c'4 d' e' } \tuplet 3/2 { c'8 d' e' } r4 \set tupletFullLengthNote = ##t \tuplet 3/2 { c'4 d' e' } \tuplet 3/2 { c'4 d' e' } } }
  \score { { \override TupletBracket.padding = #2 \tuplet 3/2 { c'4 d' e' } \override TupletBracket.staff-padding = #3 \tuplet 3/2 { c'4 d' e' } \override TupletBracket.max-slope-factor = #0 \tuplet 3/2 { c'4 g' c'' } r4 } }
  \score { { \override TupletBracket.edge-height = #'(1.5 . 0.5) \override TupletBracket.bracket-flare = #'(0.5 . 1) \override TupletBracket.shorten-pair = #'(0.5 . -0.5) \tuplet 3/2 { c'4 d' e' } \tuplet 3/2 { c''4 b' a' } } }
  \score { { \override TupletNumber.text = #tuplet-number::calc-fraction-text \tuplet 3/2 { c'4 d' e' } \override TupletNumber.stencil = ##f \tuplet 3/2 { c''4 b' a' } } }
  \score { << { \tuplet 3/2 { c''8 d'' e'' } \tuplet 3/2 { e''4 d'' c'' } r4 } \\ { \tuplet 3/2 { c'8 d' e' } \tuplet 3/2 { e'4 d' c' } r4 } >> }
  \score { { \time 6/8 \tuplet 2/3 { c'8 d' } \tuplet 4/3 { c''8 b' a' g' } \tuplet 2/3 { c'4 c'' } r4. } }
  \score { { \tuplet 3/2 { c'16 d' e' } \tuplet 3/2 { f' g' a' } \tuplet 3/2 { c''16 b' a' g' f' e' } \tuplet 6/4 { c'16 d' e' f' g' a' } r4 } }
  \score { { \grace { \tuplet 3/2 { c'16 d' e' } } f'2 \tuplet 3/2 { \grace g'8 f'4 e' d' } } }
  \score { { \tuplet 3/2 { c'2 d' e' } \tuplet 3/2 { c''1 b' a' } } }
  \score { { \tuplet 3/2 { c'4 d' \break e' } c'2 } }
  \score { { \override Beam.auto-knee-gap = #1 \tuplet 3/2 { c'8 c''' c' } \tuplet 3/2 { c'''8 c' c''' } \override TupletNumber.knee-to-beam = ##f \tuplet 3/2 { c'8 c''' c' } r4 } }

  %% Beams across line breaks.
  \score { { \override Beam.breakable = ##t c'8[ d' e' f' \break g' a' b' c''] c''16[ b' a' g' \break f' e' d' c'] r2 } }
  \score { { \override Beam.breakable = ##t \tuplet 3/2 { c'8[ d' e' } \break \tuplet 3/2 { f'8 g' a'] } r2 r1 } }

  %% Cross-staff beams.
  \score { \new PianoStaff << \new Staff = "up" { c'8[ \change Staff = "down" g \change Staff = "up" c' \change Staff = "down" g] \change Staff = "up" e'8 \change Staff = "down" c \change Staff = "up" e' \change Staff = "down" c } \new Staff = "down" { \clef bass s1 } >> }
  \score { \new PianoStaff << \new Staff = "up" { \tuplet 3/2 { c'8 \change Staff = "down" g \change Staff = "up" c' } \tuplet 3/2 { e'4 \change Staff = "down" c \change Staff = "up" e' } r2 } \new Staff = "down" { \clef bass s1 } >> }

  %% Numbers against kneed beams, and things in their way.
  \score { { \tuplet 3/2 { c'8 cis''' c' } \tuplet 3/2 { c'''8 c' cis''' } \tuplet 3/2 { g8 gis''' g } \tuplet 3/2 { g'''8 ges g''' } } }
  \score { { \tuplet 5/4 { c'16 c''' c' c''' c' } \tuplet 6/4 { c'''16 c' c''' c' cis''' c' } \tuplet 3/2 { c'16 c''' c' } r8 r4 } }
  \score { { \override TupletNumber.direction = #DOWN \tuplet 6/4 { c'16 c' c' c''' c''' c''' } \tuplet 4/3 { c'16 c' c''' c''' } r8 r4 r4 } }
  \score { { \override TupletBracket.avoid-scripts = ##f \tuplet 3/2 { c'4-> d'-> e'-> } \override TupletBracket.span-all-note-heads = ##t \tuplet 3/2 { <c' e' g'>4 <d' f' a'> <e' g' b'> } r2 } }
  \score { { \tuplet 3/2 { c'8( d' e') } \tuplet 3/2 { c''8~ c'' a' } \tuplet 3/2 { c'4\< d' e'\! } r4 } }
  \score { { \override TupletBracket.edge-text = #(cons "start" "end") \set tupletFullLength = ##t \tuplet 3/2 { c'4 d' \break e' } c'2 \tuplet 3/2 { c'2 d' \break e' } } }
}
\dump
