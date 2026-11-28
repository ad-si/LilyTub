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
  (if (defined? 'lilytub:make-grob)
      (let ((layout (ly:make-output-def)))
        (set-up-layout-scope! (ly:output-def-scope layout))
        ;; The global context appends the property defaults of the layout
        ;; to every grob description.
        (body (lambda (name)
                (lilytub:make-grob (append (assq-ref all-grob-descriptions name) (ly:output-def-lookup layout 'property-defaults))
                                   layout))
              (lambda (alist) (lilytub:make-grob alist layout))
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
                                    (set-object-property! 'LilytubTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilytubTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilytubTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilytubTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (set-up-layout-scope! (ly:output-def-scope layout))
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

;;; Percent repeats: the stencils of grobs with hand-set properties.  The
;;; grobs have no staff symbol, so a staff space is 1.

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (grob name . props)
     (let ((g (make-grob name)))
       (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
       g))
   (define (slash-event count)
     (ly:make-stream-event (ly:make-event-class 'repeat-slash-event) `((slash-count . ,count))))
   (ly:set-option 'warning-as-error #t)

   (t (show (ly:percent-repeat-interface::percent (grob 'PercentRepeat))))
   (t (show (ly:percent-repeat-interface::double-percent (grob 'DoublePercentRepeat))))
   (t (show (ly:grob-property (grob 'PercentRepeat) 'stencil)) (show (ly:grob-property (grob 'DoublePercentRepeat) 'stencil)))
   (for-each
    (lambda (props)
      (t props
         (show (ly:percent-repeat-interface::percent (apply grob 'PercentRepeat props)))
         (show (ly:percent-repeat-interface::double-percent (apply grob 'DoublePercentRepeat props)))))
    '(((slope . 2)) ((slope . 0.5)) ((thickness . 0.2)) ((thickness . 1)) ((slash-negative-kern . 0)) ((slash-negative-kern . 2.5))
      ((dot-negative-kern . 0)) ((dot-negative-kern . 1.5)) ((font-size . -3)) ((font-size . 2))
      ((slope . 1.5) (thickness . 0.3) (slash-negative-kern . 1) (dot-negative-kern . 0.5))))
   ;; beat slashes: the number of slashes comes from the event
   (for-each
    (lambda (count)
      (let ((g (grob 'RepeatSlash `(cause . ,(slash-event count)))) (h (grob 'DoubleRepeatSlash `(cause . ,(slash-event count)))))
        (t count (show (ly:percent-repeat-interface::beat-slash g)) (show (ly:grob-property h 'stencil)))))
    '(1 2 3 4 0 5/2 x))
   (t (show (ly:percent-repeat-interface::beat-slash (grob 'RepeatSlash `(cause . ,(slash-event 2)) '(slope . 1) '(thickness . 0.3)
                                                           '(slash-negative-kern . 0.5))))
      (show (ly:percent-repeat-interface::beat-slash (grob 'RepeatSlash `(cause . ,(slash-event 0)) '(dot-negative-kern . 0))))
      (show (ly:percent-repeat-interface::beat-slash
             (grob 'RepeatSlash `(cause . ,(ly:make-stream-event (ly:make-event-class 'repeat-slash-event) '()))))))
   (t (try (lambda () (ly:percent-repeat-interface::percent 1))) (try (lambda () (ly:percent-repeat-interface::double-percent 'x)))
      (try (lambda () (ly:percent-repeat-interface::beat-slash #f))))

   (ly:set-option 'warning-as-error #f)))
