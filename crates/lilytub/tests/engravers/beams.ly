\version "2.26.0"
\include "beam-engravers.ily"

%% Automatic beams in simple and compound time.
\engrave { c'8 c' c' c' c'16 c' c' c' c'8 c'16 c' }
\engrave { \time 3/4 c'8 c' c' c' c' c' c'8. c'16 c'8 c' c'4 }
\engrave { \time 6/8 c'8 c' c' c'16 c' c' c' c' c' }
\engrave { \time 2/2 c'8 c' c' c' c' c' c' c' }
\engrave { \time 5/8 c'8 c' c' c' c' c'16 c' c' c' c' c' c' c' c' c' }
\engrave { \time 7/8 c'8 c' c' c' c' c' c' }
\engrave { \time 3/8 c'16 c' c' c' c' c' c'8 c'16 c'8 c'16 }
\engrave { \time 9/8 c'8 c' c' c' c' c' c' c' c' }
\engrave { \time 12/8 c'8 c' c' c'16 c' c' c' c' c' c'8 c'4 c'4 c'8 }
\engrave { \time 4/4 c'32 c' c' c' c' c' c' c' c'64 c' c' c' c' c' c' c' c'16 c' }
\engrave { c'8 c'4 c'8 c'8 c'8 c'4 }
\engrave { c'8. c'16 c'8. c'16 c'16 c'8. c'16 c'8 c'16 }
\engrave { c'4. c'8 c'8 c'4. }
\engrave { c'8 c'2. c'16 c' c'8 }

%% Rests, skips and long notes end automatic beams.
\engrave { c'8 r c' c' r8 c'16 c' r16 c' c' c' }
\engrave { c'8 s c' c' c' s8 s4 }
\engrave { c'16 c' r8 c'8 c'16 r c'4 r }
\engrave { c'8 c' c'4 c'8 c' c'2 }
\engrave { r8 c' r c' c' r c' r }
\engrave { c'8 <c' e'> <c' e' g'> c' }

%% \partial, changes of the time signature, and bar lines.
\engrave { \partial 8 c'8 c' c' c' c' c' c' c' c' }
\engrave { \partial 4. c'8 c' c' c' c' c' c' }
\engrave { \partial 16 c'16 c'16 c' c' c' c'8 c' }
\engrave { \time 2/4 c'8 c' c' c' \time 3/8 c'8 c' c' \time 4/4 c'8 c' c' c' c' c' c' c' }
\engrave { \time 3/4 c'8 c' c' c' c' c' \time 6/8 c'8 c' c' c' c' c' }
\engrave { \cadenzaOn c'8 c' c' c' c' c' c' c' c' \cadenzaOff c'8 c' c' c' }

%% Settings of automatic beaming.
\engrave { \autoBeamOff c'8 c' c' c' \autoBeamOn c'8 c' c' c' }
\engrave { c'8 c' \autoBeamOff c' c' \autoBeamOn c' c' c' c' }
\engrave { c'8 c' \noBeam c' c' c'16 c' \noBeam c' c' c'8 c' }
\engrave { \set Timing.beatStructure = 1,1,1,1 c'8 c' c' c' c' c' c' c' }
\engrave { \set Timing.beamExceptions = #'() c'8 c' c' c' c' c' c' c' }
\engrave { \set Timing.beatBase = #1/8 \set Timing.beatStructure = 3,3,2 c'8 c' c' c' c' c' c' c' }
\engrave { \time 3,3,2 8/8 c'8 c' c' c' c' c' c' c' }
\engrave { \time 4/4 \set Timing.beamHalfMeasure = ##f c'8 c' c' c' c' c' c' c' }
\engrave { \time 3/4 \set Timing.beamHalfMeasure = ##f r4. c'8 c' c' }
\engrave { \overrideTimeSignatureSettings 4/4 #1/4 3,1 #'() \time 4/4 c'8 c' c' c' c' c' c' c' }
\engrave { \set Timing.measureLength = #5/8 \set Timing.beatStructure = 2,3 \set Timing.beatBase = #1/8 c'8 c' c' c' c' c' c' c' c' c' }

%% Subdivision.
\engrave { \set subdivideBeams = ##t c'16 c' c' c' c'32 c' c' c' c' c' c' c' c'8 c' }
\engrave { \set subdivideBeams = ##t \set Timing.beatBase = #1/8 c'32 c' c' c' c' c' c' c' c'16 c' c' c' }
\engrave { \set subdivideBeams = ##t \set beamMinimumSubdivision = #1/8 c'32 c' c' c' c' c' c' c' c' c' c' c' c' c' c' c' }
\engrave { \set subdivideBeams = ##t \set beamMaximumSubdivision = #1/16 c'32 c' c' c' c' c' c' c' c' c' c' c' c' c' c' c' }
\engrave { \set subdivideBeams = ##t \set respectIncompleteBeams = ##t c'16 c'32 c' c' c' c' c'8 r16 r2 }
\engrave { \set strictBeatBeaming = ##t c'8 c'16 c'8 c'16 c'8 c'16 c'8 c'16 c'8 c'8 }
\engrave { \time 6/8 \set subdivideBeams = ##t c'16 c' c' c' c' c' c'32 c' c' c' c' c' c' c' c' c' c' c' }

%% Manual beams.
\engrave { c'8[ c' c' c'] c'16[ c'8 c'16] c'8[ c'16 c'] }
\engrave { c'8[ c'] c'[ c'16 c'] c'8.[ c'16] c'4 }
\engrave { c'8[ r c'] r c'16[ r32 c' r16 c'] r4 }
\engrave { c'8^[ c' c'] c'_[ c' c'] c'[ c'] }
\engrave { c'4[ c'8 c'] c'2 }
\engrave { c'8[ c'4 c'8] c'2 }
\engrave { c'8[ c' c' c' c' c' c' c'] }
\engrave { c'8[ c'16 c'32 c'64 c'64] c'4 r2 }
\engrave { c'8 c'[ c'] c' c'[ c' c'] c' }
\engrave { c'8[ c'] \noBeam c'[ c'] }
\engrave { \time 3/4 c'16[ c'8 c'16 c'16 c'8.] c'4 }
\engrave { c'8[ c' }
\engrave { c'8[ c'[ c'] c'] }
\engrave { c'8 c'] c'8[ c'] }
\engrave { c'8[ s8 c'8] s8 s8[ s8] s4 }
\engrave { c'8[ ] c'8 c'4 r2 }
\engrave { << { c'8[ c' c' c'] } \\ { e8 e e e } >> }
\engrave { \set subdivideBeams = ##t c'32[ c' c' c' c' c' c' c'] c'16[ c'32 c' c' c' c' c'] r4 }
\engrave { \override Beam.stencil = ##f c'8[ c'] c' c' }
