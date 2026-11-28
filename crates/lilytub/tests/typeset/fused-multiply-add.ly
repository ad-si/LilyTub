\version "2.26.0"
#(ly:set-option 'print-pages #f)

%% Layout values that pass through expressions which LilyPond's arm64
%% binary computes with fused multiply-adds (beams, stems, tuplets, slurs,
%% ties, side positions, spanners, rotated stencils, ...).  The numbers
%% are printed unrounded: LilyTub contracts the same expressions on arm64.
%% On x86-64 neither program fuses, and the last digits differ.

#(define fma-grobs '())
#(define fma-names
  '(Beam Stem TupletBracket TupletNumber Slur PhrasingSlur Tie LaissezVibrerTie Hairpin Glissando
    TextSpanner TrillSpanner OttavaBracket LyricHyphen MultiMeasureRest Arpeggio Fingering Script
    TextScript DynamicText StemTremolo Rest NoteHead Flag Accidental DynamicLineSpanner LedgerLineSpanner))

#(define (fma-props grob)
  (case (grob::name grob)
    ((Beam) '(positions quantized-positions))
    ((Stem) '(length stem-begin-position))
    ((TupletBracket) '(positions))
    ((Slur PhrasingSlur Tie LaissezVibrerTie) '(control-points))
    (else '())))

#(define (fma-dump-grob grob)
  (if (pair? (ly:grob-basic-properties grob))
      (let ((sys (ly:grob-system grob)))
        (if (ly:grob? sys)
            (begin
              (write (grob::name grob))
              (for-each (lambda (p) (display " ") (write (ly:grob-property grob p))) (fma-props grob))
              (display " ")
              (write (ly:grob-extent grob sys X))
              (display " ")
              (write (ly:grob-extent grob sys Y))
              (newline))))))

\layout {
  \context {
    \Score
    \consists #(make-engraver
                (acknowledgers
                 ((grob-interface engraver grob source)
                  (if (memq (grob::name grob) fma-names)
                      (set! fma-grobs (cons grob fma-grobs))))))
  }
}

dump =
#(define-void-function () ()
  (for-each fma-dump-grob (reverse fma-grobs))
  (set! fma-grobs '()))

\book {
  %% Follow-beam tuplet brackets (input/regression/time-beat-structure-triple.ly).
  \score { \relative { \time 3,3,3 9/8 c'8 d e f g a b c d \tuplet 3/2 { c8 b a } g f e d c } }
  \score { { \tuplet 3/2 { c'8[ e' g'] } \tuplet 3/2 { g''8[ e'' c''] } \tuplet 5/4 { c'16[ d' e' f' g'] } \tuplet 3/2 { a'8[ c'' e''] } } }
  %% Beams: slopes, knees, feathering, rests under beams, forbidden quants.
  \score { { c'8[ g''] f'16[ a' c'' e''] c'''8[ c'] c'16[ e'' g' b''] r8 c''8[ r d''] } }
  \score { { \override Beam.grow-direction = #RIGHT c'16[ d' e' f' g' a' b' c''] \override Beam.grow-direction = #LEFT c''32[ b' a' g' f' e' d' c'] } }
  \score { { a'8[ b' c'' d''] e''16[ f'' g''32 a'' b''64 c''' d'''] \stemDown c'8[ e' g' c''] \stemNeutral f'8.[ g'16] } }
  \score { \new PianoStaff << \new Staff = "up" { c''8[ \change Staff = "down" c \change Staff = "up" e'' \change Staff = "down" g,] s2 } \new Staff = "down" { \clef bass s1 } >> }
  %% Stems, flags, tremolos, chords.
  \score { { c'4 g'' <c' e' g'>8 <f' a' c''>16 c'''32 c'2:32 g'4:16 <c'' e''>8:64 \override Stem.length = #9 c'8 } }
  %% Slurs and ties.
  \score { { c'4( g'' e' c'') c''( d'' e'' c'') g'8( c''' g' c''') <c' e'>2~ q <d'' f''>4~ q c'1\laissezVibrer } }
  \score { { \slurUp c''8( d'' e'' f'') \slurDown g'( a' b' c'') d''4\( e''( f'') g''\) a'1~ a'2 } }
  %% Side positions: scripts, dynamics, hairpins, text, fingerings, rotated stencils.
  \score { { c'4-> d'-.\f e'-1\< f'^\markup{text} g'\!\p a'-\markup \rotate #30 x b'\fermata\> c''\! } }
  \score { { \override NoteHead.rotation = #'(17 0 0) c'4 e' \override TextScript.rotation = #'(45 0 0) g'4^"rot" c''_"x" \override Hairpin.circled-tip = ##t c'2\< g'\! } }
  %% Spanners: glissandi, text and trill spanners, ottava, arpeggios.
  \score { { c'4\glissando g'' c''\startTextSpan d'' e''\stopTextSpan f''\startTrillSpan g''2\stopTrillSpan \ottava #1 c'''4 d''' \ottava #0 <c' e' g'>2\arpeggio } }
  %% Multi-measure rests and lyric hyphens.
  \score { { R1*3 \override MultiMeasureRest.expand-limit = #1 R1*5 } }
  \score { << { c'4 d' e' f' g'2 a' } \addlyrics { ex -- am -- ple text -- ing a } >> }
}
\dump
