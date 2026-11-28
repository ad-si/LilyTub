(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

(define (basename-of s)
  (let ((i (string-rindex s #\/))) (if i (substring s (+ i 1)) s)))

;; Floats are rounded to 6 decimals and negative zero becomes zero (the
;; oracle is built with fused multiply-add); file names depend on where
;; the fonts are installed.
(define (clean x)
  (cond ((pair? x) (cons (clean (car x)) (clean (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (+ 0.0 (/ (round (* x 1e6)) 1e6)))
        ((and (string? x) (string-index x #\/)) (basename-of x))
        (else x)))

(define (try thunk) (catch #t thunk (lambda (key . args) (list key args))))

(define (show s)
  (if (ly:stencil? s)
      (clean (list (ly:stencil-expr s) (ly:stencil-extent s 0) (ly:stencil-extent s 1)))
      s))

;; The variables of a layout at a staff size of 20 points whose paper has
;; been merged in, as far as the tested code looks at them.
(define (set-up-layout-scope! scope)
  (let* ((pt (/ 25.4 72.27))
         (fonts '((music . "emmentaler") (serif . "LilyPond Serif") (sans . "LilyPond Sans Serif") (typewriter . "LilyPond Monospace"))))
    (module-define! scope 'mm 1.0)
    (module-define! scope 'in 25.4)
    (module-define! scope 'pt pt)
    (layout-set-absolute-staff-size-in-module scope (* 20 pt))
    ;; A layout is scaled to staff spaces.
    (module-define! scope 'line-thickness 0.1)
    (module-define! scope 'blot-diameter 0.08)
    (module-define! scope 'property-defaults
                    `((fonts . ,fonts) (baseline-skip . 3) (word-space . 0.6) (replacement-alist . ())
                      (string-transformers . (,ly:perform-text-replacements))))))

;; Runs (body make-grob make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilypot:make-grob)
      (let ((layout (ly:make-output-def)))
        (set-up-layout-scope! (ly:output-def-scope layout))
        ;; The global context appends the property defaults of the layout
        ;; to every grob description.
        (body (lambda (name)
                (lilypot:make-grob (append (assq-ref all-grob-descriptions name) (ly:output-def-lookup layout 'property-defaults))
                                   layout))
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
        (set-up-layout-scope! (ly:output-def-scope layout))
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

;;; Arpeggios, chord brackets and chord slurs: the print, width and height
;;; callbacks of grobs with hand-set positions.  The grobs have no staff
;;; symbol, so a staff space is 1.

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (arpeggio name . props)
     (let ((g (make-grob name)))
       (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
       g))
   (ly:set-option 'warning-as-error #t)

   ;; ---- Arpeggio ----
   (for-each
    (lambda (positions)
      (t positions (show (ly:arpeggio::print (arpeggio 'Arpeggio `(positions . ,positions))))))
    '((-2 . 2) (0 . 0) (-1 . 0) (0 . 1) (-0.5 . 0.5) (-4 . 7) (1.25 . 3.5) (-1/2 . 3/2)))
   ;; an empty interval counts as no positions
   (let ((g (arpeggio 'Arpeggio '(positions . (3 . 1)))))
     (ly:expect-warning "no heads for arpeggio found?")
     (t (ly:arpeggio::print g) g))
   (for-each
    (lambda (dir)
      (t dir (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . (-2 . 2)) `(arpeggio-direction . ,dir))))
         (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . (0 . 0)) `(arpeggio-direction . ,dir))))))
    '(1 -1 0))
   (t (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . (-2 . 2)) '(font-size . -3))))
      (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . (-2 . 2)) '(font-size . 2) '(arpeggio-direction . 1)))))
   ;; no positions: a transparent arpeggio gets the height of one squiggle, others die
   (t (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . ()) '(transparent . #t))))
      (show (ly:arpeggio::print (arpeggio 'Arpeggio '(positions . (2 . -2)) '(transparent . #t))))
      (show (ly:arpeggio::print (arpeggio 'Arpeggio '(transparent . #t) '(arpeggio-direction . -1)))))
   (let ((g (arpeggio 'Arpeggio '(positions . ()))))
     (ly:expect-warning "no heads for arpeggio found?")
     (t (ly:arpeggio::print g) g (ly:grob-property g 'positions 'gone)))
   ;; the properties computed for a grob without stems
   (let ((g (arpeggio 'Arpeggio)))
     (t (ly:arpeggio::calc-positions g) (ly:arpeggio::calc-cross-staff g) (ly:grob-property g 'cross-staff)
        (ly:grob-property g 'positions))
     (ly:expect-warning "no heads for arpeggio found?")
     (t (ly:grob-property g 'stencil) g))
   ;; width and height
   (let ((g (arpeggio 'Arpeggio '(positions . (-2 . 2)))) (h (arpeggio 'Arpeggio '(positions . (-2 . 2)) '(cross-staff . #t))))
     (t (clean (ly:arpeggio::width g)) (clean (ly:grob-property g 'X-extent)) (clean (ly:arpeggio::pure-height g 0 1))
        (clean (ly:grob-extent g g 1)) (clean (ly:grob-pure-height g g 0 1)))
     (t (ly:arpeggio::pure-height h 0 1) (ly:grob-pure-height h h 0 1) (ly:grob-property-data h 'stencil)
        (clean (ly:grob-extent h h 1))))
   (t (try (lambda () (ly:arpeggio::print 1))) (try (lambda () (ly:arpeggio::width 'x))) (try (lambda () (ly:arpeggio::pure-height #f 0 1)))
      (try (lambda () (ly:arpeggio::calc-positions '()))) (try (lambda () (ly:arpeggio::calc-cross-staff "g"))))

   ;; ---- ChordBracket ----
   (for-each
    (lambda (positions)
      (t positions (show (ly:chord-bracket::print (arpeggio 'ChordBracket `(positions . ,positions))))))
    '((-2 . 2) (0 . 0) (-4 . 7) (1.25 . 3.5) (3 . 1) ()))
   (t (show (ly:chord-bracket::print (arpeggio 'ChordBracket '(positions . (-2 . 2)) '(direction . 1))))
      (show (ly:chord-bracket::print (arpeggio 'ChordBracket '(positions . (-2 . 2)) '(direction . 0))))
      (show (ly:chord-bracket::print (arpeggio 'ChordBracket '(positions . (-2 . 2)) '(thickness . 3) '(protrusion . 1.5))))
      (show (ly:chord-bracket::print (arpeggio 'ChordBracket '(positions . (-2 . 2)) '(thickness . 0) '(protrusion . 0))))
      (show (ly:chord-bracket::print (arpeggio 'ChordBracket '(positions . (-2 . 2)) '(protrusion . -1)))))
   (let ((g (arpeggio 'ChordBracket '(positions . (-2 . 2)))) (h (arpeggio 'ChordBracket '(direction . 1) '(protrusion . 2))))
     (t (clean (ly:chord-bracket::width g)) (clean (ly:grob-property g 'X-extent)) (clean (ly:grob-extent g g 0))
        (clean (ly:grob-extent g g 1)) (clean (ly:chord-bracket::width h))))
   (t (try (lambda () (ly:chord-bracket::print 1))) (try (lambda () (ly:chord-bracket::width 'x))))

   ;; ---- ChordSlur ----
   (for-each
    (lambda (positions)
      (t positions (show (ly:chord-slur::print (arpeggio 'ChordSlur `(positions . ,positions))))))
    '((-2 . 2) (0 . 0) (0 . 1.2) (0 . 1.9) (0 . 2.6) (-4 . 7) (-20 . 30)))
   (t (show (ly:chord-slur::print (arpeggio 'ChordSlur '(positions . (-2 . 2)) '(direction . 1))))
      (show (ly:chord-slur::print (arpeggio 'ChordSlur '(positions . (-2 . 2)) '(thickness . 3) '(line-thickness . 2))))
      (show (ly:chord-slur::print (arpeggio 'ChordSlur '(positions . (-2 . 2)) '(dash-definition . ((0 1 0.4 0.75))))))
      (show (ly:chord-slur::print (arpeggio 'ChordSlur '(positions . (-2 . 2)) '(dash-definition . ((0 0.5 1 1) (0.5 1 0.1 0.75)))))))
   (let ((g (arpeggio 'ChordSlur '(positions . (-2 . 2))))
         (h (arpeggio 'ChordSlur '(positions . (-2 . 2)) '(cross-staff . #t)))
         (i (arpeggio 'ChordSlur '(positions . (-2 . 2))))
         (j (arpeggio 'ChordSlur '(positions . (-2 . 2))))
         (s1 (arpeggio 'ChordSlur '(positions . (-4 . 4))))
         (s2 (arpeggio 'ChordSlur '(positions . (-4 . 4)) '(cross-staff . #t))))
     (ly:grob-set-object! i 'vertically-spanning-surrogate s1)
     (ly:grob-set-object! j 'vertically-spanning-surrogate s2)
     (t (clean (ly:chord-slur::width g)) (clean (ly:grob-extent g g 0)) (clean (ly:chord-slur::width h))
        (ly:grob-property-data h 'stencil) (clean (ly:chord-slur::width i)) (clean (ly:grob-extent s1 s1 0))
        (clean (ly:chord-slur::width j)) (ly:grob-property-data s2 'stencil) (ly:grob-property-data j 'stencil)))
   (t (try (lambda () (ly:chord-slur::print 1))) (try (lambda () (ly:chord-slur::width 'x))))

   (ly:set-option 'warning-as-error #f)))
