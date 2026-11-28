\version "2.26.0"
#(ly:set-option 'print-pages #f)
\include "dump.ily"

\book {
  %% Slopes, directions, concave beams.
  \score { { c'8 d' e' f' g' a' b' c'' c''8 b' a' g' f' e' d' c' } }
  \score { { c'8 c'' c' c'' g'8 g' g' g' a'8 b' b' a' b'8 a' a' b' } }
  \score { { c'8 e' g' c'' c''8 g' e' c' e'8 c' c' e' c''8 e'' e'' c'' } }
  \score { { c''16 d'' e'' f'' g'' a'' b'' c''' c'''16 b'' a'' g'' f'' e'' d'' c'' } }
  \score { { a'8 b' b'8 a' b'8 b' a'8 c'' g'8 b' b'8 d'' } }
  \score { { c'32 d' e' f' g' a' b' c'' d'' e'' f'' g'' a'' b'' c''' d''' c'''64 b'' a'' g'' f'' e'' d'' c'' b' a' g' f' e' d' c' b r4 } }
  \score { { <c' e' g'>8 <d' f' a'> <e' g' b'> <f' a' c''> <c' c''>8 <d' d''> <e' e''> <f' f''> } }
  \score { { e''8 e'' e'' e'' e''16 e'' e'' e'' e''32 e'' e'' e'' e'' e'' e'' e'' r8 } }
  \score { { a8 a a a a16 a a a a32 a a a a a a a r8 } }
  \score { { c'8. d'16 e'8. f'16 g'16 a'8. b'16 c''8. } }
  \score { { c'8 d'16 e' f'8 g'16 a' b'16 c'' d''8 e''16 f'' g''8 } }
  \score { { c'8[ d' e' f' g' a' b' c''] c''8[ c'] c'8[ c''] r2 } }

  %% Knees.
  \score { { c8 c''' c c''' c16 c''' c c''' c8 c''' } }
  \score { { \override Beam.auto-knee-gap = #3 c'8 g'' c' g'' \revert Beam.auto-knee-gap c'8 g'' c' g'' } }
  \score { { c,8 e'' c, e'' g16 f''' g f''' g8 f''' } }
  \score { { \stemUp c'8[ \stemDown c''] \stemUp c'16[ \stemDown c'' \stemUp c' \stemDown c''] \stemNeutral r2 } }

  %% Rests under beams.
  \score { { c'8[ r c'] r c''8[ r c''] r c'16[ r r c'] c''16[ r8 c''16] } }
  \score { { \override Stem.stemlet-length = #0.75 c'8[ r c'] r c''8[ r16 c'' r c''8] r8 } }
  \score { { r8[ c' r] r8 g''8[ r g''] r8 } }

  %% Two voices.
  \score { << { c''8 d'' e'' f'' g''16 f'' e'' d'' c''8 r } \\ { c'8 d' e' f' g'16 f' e' d' c'8 r } >> }
  \score { << { e''8 r e''[ r e''] r4. } \\ { c'8[ r c'] r c'4 r } >> }

  %% Grace notes.
  \score { { \grace { c'16 d' e' } f'4 \grace { g''16 f'' e'' d'' } c''4 \acciaccatura { c'16 d' } e'2 } }
  \score { { \grace { c'16[ g''] } f'4 \grace { c'32 d' e' f' } g'4 r2 } }

  %% Feathered beams, manual positions, settings.
  \score { { \override Beam.grow-direction = #RIGHT c'16[ d' e' f' g' a' b' c''] \override Beam.grow-direction = #LEFT c''16[ b' a' g' f' e' d' c'] } }
  \score { { \override Beam.positions = #'(3 . 4) c'8 d' e' f' \override Beam.positions = #'(-4 . -4) c''8 b' a' g' } }
  \score { { \override Beam.damping = #+inf.0 c'8 d' e' f' \override Beam.damping = #0 c'8 d' e' f' } }
  \score { { \override Beam.concaveness = #10000 c'8 e' g' c'' \override Beam.concaveness = #0 c'8 c'' c'' e'' } }
  \score { { \override Beam.skip-quanting = ##t c'8 d' e' f' \revert Beam.skip-quanting \override Beam.inspect-quants = #'(2.5 . 3) c'8 d' e' f' } }
  \score { { \override Beam.beam-thickness = #0.3 \override Beam.length-fraction = #1.3 c'16 d' e' f' g'32 a' b' c'' d'' e'' f'' g'' r4 } }
  \score { { \override Stem.french-beaming = ##t c'16 d' e' f' g'32 a' b' c'' d'' e'' f'' g'' r4 } }
  \score { { \override Stem.direction = #DOWN c'8 d' e' f' \override Stem.direction = #UP c''8 d'' e'' f'' } }
  \score { { \override Beam.details.region-size = #4 \override Beam.details.stem-length-demerit-factor = #20 c'8 d' e' f' g' a' b' c'' } }

  %% Accidentals, clefs and other things that beams collide with.
  \score { { cis'8 dis' eis' fis' gis'16 ais' bis' cis'' ces''8 bes' } }
  \score { { \clef bass c8 d e f \clef treble g'8 a' \clef bass b,8 c } }
  \score { { c'8 d' \key d \major e' fis' \time 3/4 g'8 a' b' cis'' d'' e'' } }
  \score { { c'8-. d'-> e'-^ f'-- g'8(\f a' b' c'')\p } }
  \score { { <c' e'>8 <d' fis'> <ees' g'> <f' aes'> <g' b'!>16 <a' cis''> <bes' d''> <c'' e''> r4 } }

  %% Chord tremolos and tremolo beams.
  \score { { \repeat tremolo 8 { c'16 e' } \repeat tremolo 4 { c'16 g'' } \repeat tremolo 4 { c''32 e'' } r4 } }
  \score { { \repeat tremolo 16 { c'32 e' } } }
  \score { { \repeat tremolo 4 { <c' e'>16 <g' c''> } c'8:16 d':32 e'4:8 } }
  \score { { \repeat tremolo 16 { cis'32 ees' } } }
  \score { { \repeat tremolo 8 { cis'32 eis' } \repeat tremolo 8 { <ces' ees'>32 <fis' ais'> } } }
  \score { { \time 2/1 \repeat tremolo 32 { c'32 ees' } } }

  %% Beamlets, gaps and other details.
  \score { { \override Stem.beamlet-default-length = #'(0.5 . 2.0) \override Stem.beamlet-max-length-proportion = #'(0.3 . 0.9) c'8.[ d'16 e'16 f'8.] g'16[ a'8 b'16] c''8[ d''16. e''32] } }
  \score { { \override Stem.max-beam-connect = #1 c'16[ d' e' f'] \override Stem.max-beam-connect = #2 g'32[ a' b' c''] r8 r2 } }
  \score { { \override Beam.gap = #1.5 \override Beam.gap-count = #1 c'16[ d' e' f'] \override Beam.gap-count = #3 g'32[ a' b'16 c''] r8 r2 } }
  \score { { \override Beam.clip-edges = ##f c'16[ d' e'32 f' g' a'] \override Beam.neutral-direction = #UP b'8[ b'] r2 } }
  \score { { \set subdivideBeams = ##t c'32 d' e' f' g' a' b' c'' c''16 b'32 a' g' f' e' d' \set strictBeatBeaming = ##t c'8 d'16 e'8 f'16 g'8 } }
  \score { { \magnifyStaff #2/3 c'8 d' e' f' g'16 a' b' c'' d''8 e'' } }
  \score { \new Staff \with { \override StaffSymbol.line-count = #3 } { c'8 d' e' f' g'16 a' b' c'' d''8 e'' } }
  \score { \new TabStaff { c8 d e f g16 a b c' d'8 e' } }
  \score { \new RhythmicStaff { c'8 c' c'16 c' c' c' c'8[ r c'] c'32 c' c' c' } }
  \score { { c'8 d' e' f' g' a' b' c'' } \layout { \context { \Voice \remove Auto_beam_engraver } } }
}
\dump
