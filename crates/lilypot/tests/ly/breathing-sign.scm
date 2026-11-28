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

;;; Breathing signs: the divisiones of Gregorian chant and the offset
;;; callback, for grobs without a staff symbol.

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (grob name . props)
     (let ((g (make-grob name)))
       (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
       g))
   (ly:set-option 'warning-as-error #t)

   (for-each
    (lambda (props)
      (t props
         (show (ly:breathing-sign::divisio-minima (apply grob 'BreathingSign props)))
         (show (ly:breathing-sign::divisio-maior (apply grob 'BreathingSign props)))
         (show (ly:breathing-sign::divisio-maxima (apply grob 'BreathingSign props)))
         (show (ly:breathing-sign::finalis (apply grob 'BreathingSign props)))))
    '(() ((thickness . 1)) ((thickness . 3.5)) ((thickness . 0)) ((thickness . -2)) ((direction . -1))))
   (t (show (ly:breathing-sign::divisio-minima (grob 'Divisio))) (show (ly:breathing-sign::divisio-maior (grob 'Divisio))))
   ;; the offset: zero without a staff; the direction must not be CENTER
   (t (ly:breathing-sign::offset-callback (grob 'BreathingSign)) (ly:breathing-sign::offset-callback (grob 'BreathingSign '(direction . -1))))
   (let ((g (grob 'BreathingSign '(direction . 0))) (h (make-grob-from-alist '((meta . ((name . Bare) (classes . (Item)) (interfaces . (grob-interface))))))))
     (ly:expect-warning "direction of grob BreathingSign must be UP or DOWN; using UP")
     (t (ly:breathing-sign::offset-callback g) (ly:grob-property g 'direction))
     (ly:expect-warning "direction of grob Bare must be UP or DOWN; using UP")
     (t (ly:breathing-sign::offset-callback h) (ly:grob-property h 'direction) (ly:breathing-sign::offset-callback h)))
   (t (try (lambda () (ly:breathing-sign::divisio-minima 1))) (try (lambda () (ly:breathing-sign::divisio-maior 'x)))
      (try (lambda () (ly:breathing-sign::divisio-maxima #f))) (try (lambda () (ly:breathing-sign::finalis '())))
      (try (lambda () (ly:breathing-sign::offset-callback "g")))
      (try (lambda () (ly:breathing-sign::set-breath-properties 1 2 3)))
      (try (lambda () (ly:breathing-sign::set-breath-properties (grob 'BreathingSign) 2 'comma))))

   (ly:set-option 'warning-as-error #f)))
