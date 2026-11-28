\version "2.26.0"

#(define (show x) (write x) (newline))

% assignments of all kinds
num = 42
neg = -3.5
str = "a \"quoted\" string"
sym = #'foo
lst = #'(1 2 3)
dur = ##{ 4. #}
pit = ##{ cis' #}
mus = { c'4 d' }
mrk = \markup \bold { "one" \italic two }
mrkl = \markuplist { a b \column { c d } }
foo.bar = 5
foo.baz.qux = "nested"
ctxmod = \with { \consists Bar_engraver fontSize = #2 }
#(show num) #(show neg) #(show str) #(show sym) #(show lst) #(show dur) #(show pit)
#(show mrk) #(show mrkl) #(show foo)
#(display-scheme-music mus)
#(show (ly:context-mod? ctxmod))

% music functions
twice = #(define-music-function (m) (ly:music?) #{ #m #m #})
opt = #(define-music-function (n m) ((integer? 1) ly:music?) (make-music 'SequentialMusic 'elements (make-list n m)))
scm = #(define-scheme-function (a b) (number? string?) (list a b))
ev = #(define-event-function (s) (string?) #{ -\markup #s #})
#(display-scheme-music #{ \twice c'4 #})
#(display-scheme-music #{ \opt 3 d'8 \opt e'8 #})
#(show (scm 1 "x"))
#(display-scheme-music #{ c'4\ev "txt" #})
#(show #{ \scm 2 "y" #})

% Scheme inside music, $ and # forms
#(define n 3)
#(display-scheme-music #{ \repeat unfold #n { $(make-music 'NoteEvent 'pitch (ly:make-pitch 0 0) 'duration (ly:make-duration 2)) } #})
#(show (map ly:music? (list #{ c' #} #{ { c' } #} #{ <c' e'> #})))
#(show #{ 4*2/3 #})
#(show #{ \markup \bold x #})
#(show (ly:pitch? #{ bes,, #}))
#(show #{ #n #})
#(show #{ Staff.NoteHead.color #})
#(show #{ ##t #})

% header / paper / layout / midi blocks
\header { title = "T" composer = \markup \italic "C" tagline = ##f }
#(show (module-ref $defaultheader 'title))
\paper { indent = 0\mm line-width = 15\cm ragged-right = ##t #(set-paper-size "a5") }
#(show (ly:output-def-lookup $defaultpaper 'indent))
#(show (ly:output-def-lookup $defaultpaper 'ragged-right))
#(show (ly:output-def-lookup $defaultpaper 'papersizename))
\layout { \context { \Staff \remove Time_signature_engraver \override Stem.thickness = #2 } }
#(show (ly:output-def? $defaultlayout))
#(show (ly:context-def? (ly:output-def-lookup $defaultlayout 'Staff)))
#(show (ly:assoc-get 'description (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Staff) 'description) 'none))
#(show (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Voice) 'context-name))
#(show (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Staff) 'accepts))
#(show (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Score) 'default-child))
#(show (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Staff) 'aliases))
#(show (map car (ly:context-def-lookup (ly:output-def-lookup $defaultlayout 'Staff) 'translator-mods)))
\midi { \tempo 4 = 90 }
#(show (ly:output-def? $defaultmidi))

% includes and conditionals
\include "english.ly"
#(display-scheme-music #{ cs'4 ef' #})
\language "nederlands"
#(display-scheme-music #{ cis'4 es' #})
#(show (ly:version))
#(show (ly:parser-output-name))
\void \displayLilyMusic { c'4 \tweak color #red d' \single \override Stem.color = #blue e' }
