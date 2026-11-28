;;; Beams, tuplet brackets and tuplet numbers: what their callbacks do for
;;; grobs made by hand, as far as that needs no stems, note columns or
;;; staff symbols.  (The engravers, the beaming and the layout of beams
;;; with stems are compared in tests/engravers/beams*.ly and tests/typeset.)  See grobs.scm for how the
;;; grobs are made and how diagnostics are compared.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

;; Runs (body make-grob make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilypot:make-grob)
      (let ((layout (ly:make-output-def)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (body (lambda (name) (lilypot:make-grob name layout))
              (lambda (alist) (lilypot:make-grob alist layout))
              layout))
      (let* ((done #f)
             (layout (ly:output-def-clone $defaultlayout))
             (eng (lambda (context)
                    (make-engraver
                     ((process-music engraver)
                      (if (not done)
                          (begin
                            (set! done #t)
                            (body (lambda (name) (ly:engraver-make-grob engraver name '()))
                                  (lambda (alist)
                                    (set-object-property! 'LilypotTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilypotTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilypotTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilypotTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

(define (beam-tests make-grob make-grob-from-alist layout)
  (define (make class name interfaces props)
    (make-grob-from-alist
     (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . ,(cons 'grob-interface interfaces))))))))
  (define (item name . props) (make 'Item name '() props))
  (define (spanner name . props) (make 'Spanner name '() props))
  (define (beam . props) (make 'Spanner 'Beam '(beam-interface) props))

  (ly:set-option 'warning-as-error #t)

  ;; ---- the type of the tuplet descriptions ----
  (t (map ly:tuplet-description? (list 1 'x "s" (ly:make-moment 1) '() (item 'X))))

  ;; ---- Beam: X positions from the segments ----
  (t (ly:beam::calc-x-positions
      (beam '(beam-segments . (((vertical-count . 0) (horizontal 1.0 . 4.5))
                               ((vertical-count . 1) (horizontal -0.5 . 2.0)))))))
  ;; a segment without (usable) extent counts as (0 . 0)
  (t (ly:beam::calc-x-positions (beam '(beam-segments . (((vertical-count . 0) (horizontal 1.0 . 4.5)) ((vertical-count . 2))))))
     (ly:beam::calc-x-positions (beam '(beam-segments . (((horizontal . x)) ((horizontal 2 . 3))))))
     (ly:beam::calc-x-positions (beam '(beam-segments . (((horizontal 3 . 1/2)))))))
  ;; no segments: the position of the beam itself
  (t (ly:beam::calc-x-positions (beam)) (ly:beam::calc-x-positions (beam '(beam-segments . not-a-list))))
  (t (try (lambda () (ly:beam::calc-x-positions (beam '(beam-segments . (5)))))))

  ;; ---- Beam: callbacks of a beam without stems ----
  (let ((b (beam '(positions . (1 . 2.5)) '(knee . #t))))
    (t (ly:grob-array-length (ly:beam::calc-normal-stems b)) (ly:beam::calc-beaming b) (ly:beam::set-stem-lengths b)
       (ly:beam::calc-stem-shorten b) (ly:beam::tremolo-springs-and-rods b) (ly:beam::print b))
    ;; it has no direction: it is removed
    (ly:expect-warning "removing beam with no stems")
    (t (ly:beam::calc-direction b) b (ly:grob-interfaces b) (ly:grob-property b 'positions)))
  ;; stems without beaming are passed over
  (let ((b (beam)) (s (item 'Stem)))
    (ly:pointer-group-interface::add-grob b 'stems s)
    (t (ly:beam::calc-beaming b) (ly:grob-property s 'beaming)))

  ;; ---- Beam: rests that are not under a beam keep their offset ----
  (let ((rest (item 'Rest)) (placed (item 'Rest '(staff-position . 2))) (stem (item 'Stem)))
    (t (ly:beam::rest-collision-callback rest 1.5) (ly:beam::rest-collision-callback rest 'x) (ly:beam::rest-collision-callback rest)
       (ly:beam::rest-collision-callback placed 2) (ly:beam::rest-collision-callback placed))
    (t (ly:beam::pure-rest-collision-callback rest 0 1 0.5) (ly:beam::pure-rest-collision-callback rest 0 1)
       (ly:beam::pure-rest-collision-callback rest 0 1 'x))
    ;; a stem without a beam
    (ly:grob-set-object! rest 'stem stem)
    (t (ly:beam::rest-collision-callback rest 0.25) (ly:beam::pure-rest-collision-callback rest 0 1 0.75))
    ;; a beam that is none, and one without normal stems
    (ly:grob-set-object! stem 'beam (spanner 'NotABeam))
    (t (ly:beam::rest-collision-callback rest 0.25) (ly:beam::pure-rest-collision-callback rest 0 1 0.75))
    (ly:grob-set-object! stem 'beam (beam '(direction . 1)))
    (t (ly:beam::rest-collision-callback rest -1) (ly:beam::pure-rest-collision-callback rest 0 1 3/4)))

  ;; ---- argument types ----
  (t (try (lambda () (ly:beam::calc-direction 1))) (try (lambda () (ly:beam::calc-normal-stems 'x)))
     (try (lambda () (ly:beam::calc-beaming "beam"))) (try (lambda () (ly:beam::calc-stem-shorten '()))))
  (t (try (lambda () (ly:beam::calc-beam-segments (item 'X)))) (try (lambda () (ly:beam::tremolo-springs-and-rods (item 'X))))
     (try (lambda () (ly:beam::quanting 1 '(1 . 2) #f))) (try (lambda () (ly:beam::set-stem-lengths #f))))
  (t (try (lambda () (ly:beam::rest-collision-callback 1 2))) (try (lambda () (ly:beam::pure-rest-collision-callback 'x 0 1 2))))
  (t (try (lambda () (ly:tuplet-bracket::calc-direction 1))) (try (lambda () (ly:tuplet-bracket::calc-x-positions (item 'X))))
     (try (lambda () (ly:tuplet-bracket::calc-positions (item 'X)))) (try (lambda () (ly:tuplet-bracket::print 'x)))
     (try (lambda () (ly:tuplet-bracket::calc-cross-staff (item 'X)))))

  ;; ---- TupletBracket ----
  (let ((bracket (spanner 'TupletBracket)))
    ;; no note columns: up
    (t (ly:tuplet-bracket::calc-direction bracket))
    (ly:expect-warning "TupletBracket.X-positions requested before line breaking")
    (t (ly:tuplet-bracket::calc-x-positions bracket)))

  ;; ---- TupletNumber ----
  (let ((number (spanner 'TupletNumber '(text . "3")))
        (bracket (spanner 'TupletBracket '(positions . (1.0 . 3.5)) '(X-positions . (0.0 . 4.0)))))
    (ly:grob-set-object! number 'bracket bracket)
    (ly:expect-warning "TupletNumber.X-offset accessed before line breaking")
    (t (ly:tuplet-number::calc-x-offset number))
    (ly:expect-warning "TupletBracket.Y-offset accessed before line breaking")
    (t (ly:tuplet-number::calc-y-offset number))
    ;; a number whose bracket is dead, or missing, dies too
    (ly:grob-suicide! bracket)
    (t (ly:tuplet-number::print number) number)
    (let ((lonely (spanner 'TupletNumber '(text . "3"))))
      (t (ly:tuplet-number::print lonely) lonely)))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory beam-tests)
