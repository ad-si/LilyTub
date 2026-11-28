\version "2.26.0"
\include "trace.ily"

%% \set and \unset, with and without context, \once.
\trace \layout { } { \set Staff.instrumentName = "Vl." c'4 \unset Staff.instrumentName \set fontSize = 2 d'4 \unset fontSize e'4 }
\trace \layout { } { \once \set Score.skipBars = ##t c'4 \once \unset Staff.fontSize d'4 \set Timing.measureLength = #3/4 e'4 }
\trace \midi { } { \set Staff.midiInstrument = "oboe" c'4 \set Score.tempoWholesPerMinute = #30 d'4 }
\trace \layout { } \new Staff { \set Score.currentBarNumber = 5 \set Voice.autoBeaming = ##f c'8 \set Staff.noSuchProperty = 1 \unset Staff.noSuchProperty d'8 }
\trace \layout { } { \set Staff.fontSize = "bad" c'4 }

%% \override, \revert, \once, \temporary, \tweak, nested properties.
\trace \layout { } { \override NoteHead.color = #red c'4 \revert NoteHead.color \once \override Staff.Stem.direction = #UP d'4 \override Voice.Beam.positions = #'(1 . 2) e'4 }
\trace \layout { } { \override Score.SpacingSpanner.spacing-increment = 2 \override Staff.TimeSignature.break-visibility = #all-visible \temporary \override NoteHead.color = #blue c'4 \revert NoteHead.color d'4 }
\trace \layout { } { \override Staff.VerticalAxisGroup.staff-staff-spacing.basic-distance = 12 \revert Staff.VerticalAxisGroup.staff-staff-spacing.basic-distance \once \revert Stem.length c'4 }
\trace \layout { } { #(make-music 'OverrideProperty 'symbol 'NoSuchGrob 'grob-property-path '(color) 'grob-value 1 'pop-first #t) #(make-music 'RevertProperty 'symbol 'NoSuchGrob 'grob-property-path '(color)) #(make-music 'OverrideProperty 'symbol 'NoteHead 'grob-property 'color 'grob-value 2) #(make-music 'RevertProperty 'symbol 'NoteHead 'grob-property 'color) c'4 \tweak color #red d'4 <\tweak Accidental.color #blue cis' e'>4 -\tweak direction #UP -. }
\trace \midi { } { \override NoteHead.color = #red c'4 \revert NoteHead.color d'4 }

%% Property-setting shorthands.
\trace \layout { } { \voiceOne c'4 \oneVoice \stemUp d'4 \stemNeutral \slurDashed e'4 \slurSolid \hide NoteHead f'4 \undo \hide NoteHead \omit Staff.Clef g'4 }
\trace \layout { } { \clef bass c4 \key d \major \time 3/4 d4 \tempo 4 = 60 e4 \clef "treble_8" f4 \cadenzaOn g4 \cadenzaOff \numericTimeSignature a4 }
\trace \midi { } { \clef bass c4 \key d \major \time 3/4 d4 \tempo 4 = 60 e4 \tempo "Allegro" f4 }
\trace \layout { } { \time 6/8 c'4. \time 2,3 5/8 d'4 e'4. \time 4/4 \partial 4 f'4 g'1 \partial 8*3 a'4. }
\trace \layout { } \new Staff { \partial 8 c'8 \time 2/2 d'1 \bar "||" \omit Score.BarNumber e'1 \once \time 3/4 f'2. }
\trace \layout { } { \accidentalStyle modern c'4 \autoBeamOff d'8 e' \ottava 1 f''4 \ottava 0 \transposition bes g'4 \stopStaff \startStaff a'4 }

%% \applyContext, \applyOutput, \context ... \applyContext.
\trace \layout { } { c'4 \applyContext #(lambda (ctx) (format #t "applied in ~a at ~a\n" (ly:context-name ctx) (ly:context-current-moment ctx))) d'4 \context Staff \applyContext #(lambda (ctx) (ly:context-set-property! ctx 'instrumentName "set") (format #t "applied in ~a ~a\n" (ly:context-name ctx) (ly:context-property ctx 'instrumentName))) e'4 }
\trace \layout { } { \applyContext #(lambda (ctx) (format #t "first: ~a parent ~a\n" (ly:context-name ctx) (ly:context-parent ctx))) c'4 \applyOutput Voice.NoteHead #(lambda (grob origin current) #f) d'4 }
\trace \midi { } << { c'4 \applyContext #(lambda (ctx) (format #t "children of ~a: ~a\n" (ly:context-name (ly:context-parent (ly:context-parent ctx))) (length (ly:context-children (ly:context-parent (ly:context-parent ctx)))))) d'4 } \new Staff { e'2 } >>

%% Properties read back with a callback after each change.
\trace \layout { } { \set Staff.instrumentName = "a" \applyContext #(lambda (ctx) (format #t "~s ~s ~s\n" (ly:context-property ctx 'instrumentName) (ly:context-property ctx 'fontSize 'unset) (ly:context-name (ly:context-property-where-defined ctx 'instrumentName)))) c'4 \once \set Staff.fontSize = -2 \applyContext #(lambda (ctx) (format #t "~s\n" (ly:context-property ctx 'fontSize 'unset))) d'4 \applyContext #(lambda (ctx) (format #t "~s\n" (ly:context-property ctx 'fontSize 'unset))) e'4 }
\trace \layout { } { \override Stem.length = 9 \override Stem.details.beamed-lengths = #'(1 2) \applyContext #(lambda (ctx) (let ((d (ly:context-grob-definition ctx 'Stem))) (format #t "~s ~s\n" (ly:assoc-get 'length d) (ly:assoc-get 'beamed-lengths (ly:assoc-get 'details d))))) c'4 \revert Stem.length \once \override Stem.thickness = 3 \applyContext #(lambda (ctx) (let ((d (ly:context-grob-definition ctx 'Stem))) (format #t "~s ~s\n" (ly:assoc-get 'length d) (ly:assoc-get 'thickness d)))) d'4 \applyContext #(lambda (ctx) (let ((d (ly:context-grob-definition ctx 'Stem))) (format #t "~s ~s\n" (ly:assoc-get 'length d) (ly:assoc-get 'thickness d)))) e'4 }

%% \propertySet and friends used through context modifications.
\trace \layout { } \new Staff \with { \override NoteHead.color = #red fontSize = 3 } { \applyContext #(lambda (ctx) (format #t "~s ~s\n" (ly:context-property ctx 'fontSize) (ly:assoc-get 'color (ly:context-grob-definition ctx 'NoteHead)))) c'4 }
