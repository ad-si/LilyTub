\version "2.26.0"
xv = #(define-event-function (n) (number?)
       (make-music 'ArticulationEvent 'articulation-type 'accent 'midi-extra-velocity n))
\score {
  { c'4-> d'4\xv #200 e'4\xv #-200 f'4\xv #-91 g'4\xv #37 a'4\xv #166 b'4\xv #-90 c''4\xv #-89 }
  \midi { }
}
