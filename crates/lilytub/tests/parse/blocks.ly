\version "2.26.0"

#(define (show x) (write x) (newline))

sc = \score {
  \new Staff << \new Voice { c'4 d' } \new Lyrics \lyricmode { a b } >>
  \header { piece = "P" }
  \layout { indent = 2\cm \context { \Voice \consists Ambitus_engraver } }
  \midi { }
}
#(show (ly:score? sc))
#(display-scheme-music (ly:score-music sc))
#(show (map (lambda (d) (ly:output-def-lookup d 'output-def-kind)) (ly:score-output-defs sc)))
#(show (module-ref (ly:score-header sc) 'piece))
#(show (ly:output-def-lookup (car (ly:score-output-defs sc)) 'indent))
#(show (ly:score-error? sc))

bk = \book {
  \header { title = "Book" }
  \paper { top-margin = 1\cm }
  \markup { top level \bold markup }
  \score { { c'1 } }
  \bookpart { \header { subtitle = "Part" } \score { { d'1 } } \markuplist { x y } }
  \pageBreak
  \score { { e'1 } \layout { } }
}
#(show (ly:book? bk))
#(show (length (ly:book-scores bk)))
#(show (map (lambda (s) (cond ((ly:score? s) 'score) ((ly:page-marker? s) 'marker) (else s))) (ly:book-scores bk)))
#(show (length (ly:book-book-parts bk)))
#(show (module-ref (ly:book-header bk) 'title))
#(show (ly:output-def-lookup (ly:book-paper bk) 'top-margin))
#(show (map (lambda (p) (length (ly:book-scores p))) (ly:book-book-parts bk)))

% markup syntax
#(show #{ \markup { a \bold b \italic { c d } } #})
#(show #{ \markup \column { \line { a b } \center-align c \right-align d } #})
#(show #{ \markup \override #'(font-size . 3) \with-color #red big #})
#(show #{ \markup { \musicglyph "clefs.G" \raise #1.5 x \hspace #2 \fontsize #-2 y } #})
#(show #{ \markup \score { { c'4 } \layout { } } #})
#(show (markup? #{ \markup \fill-line { left \null right } #}))
#(show #{ \markup \concat { 1 \super st } #})
#(show #{ \markuplist { \bold a \column-lines { b c } } #})
#(show #{ \markup "string with #hash and \\backslash" #})
#(show #{ \markup \wordwrap-string "some long text" #})
#(show #{ \markup { \fraction 3 4 \note { 4. } #UP \char ##x266d } #})
mycmd = \markup \bold \etc
#(show (markup? mycmd))
#(define-markup-command (shout layout props text) (markup?) (interpret-markup layout props (markup #:bold text)))
#(show (cdr #{ \markup \shout loud #}))
#(show (markup #:line ("a" #:italic "b" #:hspace 1)))

% context definitions
\layout {
  \context {
    \name "MyStaff"
    \type "Engraver_group"
    \alias "Staff"
    \accepts "Voice"
    \defaultchild "Voice"
    \consists "Clef_engraver"
    \description "A custom staff."
    clefGlyph = "clefs.C"
    \override Clef.color = #blue
  }
  \context { \Score \accepts "MyStaff" \denies "Staff" }
}
#(define ms (ly:output-def-lookup $defaultlayout 'MyStaff))
#(show (ly:context-def-lookup ms 'context-name))
#(show (ly:context-def-lookup ms 'aliases))
#(show (ly:context-def-lookup ms 'accepts))
#(show (ly:context-def-lookup ms 'default-child))
#(show (ly:context-def-lookup ms 'translator-group-type))
#(show (ly:context-def-lookup ms 'description))
#(show (ly:context-def-lookup ms 'consists))
#(show (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Score) 'accepts))
#(show (ly:context-def-lookup ms 'property-ops))

% property paths and tweaks
#(display-scheme-music #{ \override Staff.StaffSymbol.line-count = 4 \revert Staff.StaffSymbol.line-count \set Timing.measureLength = \musicLength 4*3 \unset Score.currentBarNumber #})
#(display-scheme-music #{ \tweak Accidental.color #red cis'4 -\tweak font-size 2 -"x" #})
#(display-scheme-music #{ \override NoteHead.extra-offset = #'(1 . 2) \override Score.BarNumber.break-visibility = ##(#t #t #t) \temporary \override Stem.length = 8 #})
#(display-scheme-music #{ \propertySet Staff.instrumentName "x" \propertyOverride Voice.Slur.thickness 3 \applyContext #ly:context? #})

% error recovery: each line has a mistake; parsing must continue
bad = { c'4 d' \nosuchcommand e' }
#(display-scheme-music bad)
badtwo = { c'4 d'5 e' }
#(display-scheme-music badtwo)
badthree = \relative { c' e) g ] }
#(display-scheme-music badthree)
badfour = \markup { \nosuchmarkup x }
badfive = { c'4 \override = 3 d' }
#(display-scheme-music badfive)
ok = { f'4 }
#(display-scheme-music ok)

% a header before the music of a score; output definitions before the music
scb = \score { \header { piece = "first" } \layout { indent = 3 } { c'4 } \header { opus = "2" } }
#(show (list (module-ref (ly:score-header scb) 'piece) (module-ref (ly:score-header scb) 'opus)))
#(show (map (lambda (d) (ly:output-def-lookup d 'indent)) (ly:score-output-defs scb)))
#(display-scheme-music (ly:score-music scb))

% music in an output definition, and an error inside one
\layout { \context { \Voice \remove Stem_engraver } indent = 7 \override 3 = 4 ragged-last = ##t }
#(show (ly:output-def-lookup $defaultlayout 'indent))
#(show (ly:output-def-lookup $defaultlayout 'ragged-last))
\layout { \accidentalStyle modern \set Staff.midiInstrument = "flute" }
#(show (ly:context-def? (ly:output-def-lookup $defaultlayout 'Staff)))
