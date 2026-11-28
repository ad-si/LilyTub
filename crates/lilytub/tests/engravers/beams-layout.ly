\version "2.26.0"
\include "beam-engravers.ily"

#(set! engrave-layout #t)

%% The beaming, the segments and the stencils of beams whose stems got
%% their directions and positions by a fixed rule (see engrave.ily).
\engrave { c'8 c' c' c' c'16 c' c' c' c'8 c'16 c' }
\engrave { c'8[ c'16 c' c'32 c' c' c'] c'16[ c'8 c'16] c'8.[ c'16] }
\engrave { c'16[ c'8 c'16 c'32 c'8 c'32 c'16 c'16] c'8[ c'32 c' c' c'] r8 }
\engrave { \set subdivideBeams = ##t c'32[ c' c' c' c' c' c' c'] c'16[ c'32 c' c' c' c' c'] c'32[ c' c'16 c' c'32 c'] r8 }
\engrave { \time 6/8 c'16 c' c' c' c' c' c'8 c'16 c' c' c' c'8. c'16 c'8 c'16 c'8 c'16 c'8 c'16 c' }
\engrave { \tuplet 3/2 { c'8 c'16 c' c'8 } \tuplet 5/4 { c'16 c'32 c' c'16 c' c' } \tuplet 3/2 { c'16[ c' c' } \tuplet 3/2 { c'16 c' c'] } r4 }
\engrave { c'8[ r c'] c'16[ r32 c' r16 c'] c'8[ r16 c'] r16 c'[ r c'] }
\engrave { \repeat tremolo 8 { c'16 e' } \repeat tremolo 4 { c'32 e' } \repeat tremolo 2 { c'8 e' } r8 }
\engrave { c'64[ c' c' c' c'32 c' c'16 c'8] c'8[ c'16 c'32 c'64 c'64] c'128[ c' c' c' c'32.] r16 r4 }
\engrave { \override Stem.beamlet-default-length = #'(0.5 . 2.0) \override Stem.beamlet-max-length-proportion = #'(0.3 . 0.9) c'8.[ c'16 c'16 c'8.] c'16[ c'8 c'16] c'8[ c'16. c'32] }
\engrave { \override Stem.max-beam-connect = #1 c'16[ c' c' c'] \override Stem.max-beam-connect = #2 c'32[ c' c' c'] r8 r2 }
\engrave { \override Beam.gap = #1.5 \override Beam.gap-count = #1 c'16[ c' c' c'] \override Beam.gap-count = #3 c'32[ c' c'16 c'] r8 r2 }
\engrave { \override Beam.beam-thickness = #0.3 \override Beam.length-fraction = #0.8 \override Stem.thickness = #2.5 c'16[ c' c'32 c' c' c'] r4 r2 }
\engrave { \override Beam.clip-edges = ##f c'16[ c' c'32 c' c' c'] \override Beam.break-overshoot = #'(1 . 2) c'8[ c'] r2 }
\engrave { \grace { c'16 d' e' f' } c'4 \grace { c'32[ d'16 e'32] } c'4 r2 }
\engrave { c'8[ s8 c'8] s8[ s8] r4 r4 }
