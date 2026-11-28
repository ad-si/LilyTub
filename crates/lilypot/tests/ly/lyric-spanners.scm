;;; Lyric extenders, and the spacing rods of lyric hyphens and vowel
;;; transitions, as far as they can run outside a system: the paths that end
;;; before a system, its columns or the spacing engine are needed.
;;; See grobs.scm for how the grobs are made.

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

(define (lyric-tests make-grob make-grob-from-alist layout)
  (define (item name . props)
    (make-grob-from-alist
     (append props `((meta . ((name . ,name) (classes . (Item)) (interfaces . (grob-interface))))))))
  (define (at parent x grob)
    (ly:grob-set-parent! grob X parent)
    (ly:grob-translate-axis! grob x X)
    grob)

  (ly:set-option 'warning-as-error #t)

  ;; ---- Lyric_extender::print: no heads, no line ----
  (let* ((sys (item 'Sys))
         (left (at sys 2.0 (item 'L '(X-extent . (-1.0 . 1.5)))))
         (right (at sys 12.0 (item 'R '(X-extent . (-0.75 . 2.0)))))
         (next (at sys 14.0 (item 'N '(X-extent . (0.0 . 2.0)))))
         (g (make-grob 'LyricExtender))
         (h (make-grob 'LyricExtender)))
    (ly:spanner-set-bound! g LEFT left)
    (ly:spanner-set-bound! g RIGHT right)
    (ly:spanner-set-bound! h LEFT left)
    (ly:spanner-set-bound! h RIGHT right)
    (ly:grob-set-object! h 'next next)
    (t (ly:lyric-extender::print g) (ly:lyric-extender::print h) (ly:grob-property g 'stencil) (ly:grob-extent g g X)
       (ly:grob-extent g g Y)))

  ;; ---- Lyric_hyphen::set_spacing_rods ----
  (let ((g (make-grob 'LyricHyphen))
        (left (item 'L)))
    (t (ly:lyric-hyphen::set-spacing-rods g))
    (ly:spanner-set-bound! g LEFT left)
    (t (ly:lyric-hyphen::set-spacing-rods g) (try (lambda () (ly:lyric-hyphen::set-spacing-rods left)))
       (try (lambda () (ly:lyric-hyphen::set-spacing-rods 'x)))))

  ;; ---- Vowel_transition::set_spacing_rods ----
  (let ((g (make-grob 'VowelTransition))
        (h (make-grob 'VowelTransition))
        (left (item 'L))
        (right (item 'R)))
    (t (ly:grob-property g 'minimum-length) (ly:vowel-transition::set-spacing-rods g))
    (ly:spanner-set-bound! g RIGHT right)
    (t (ly:vowel-transition::set-spacing-rods g))
    ;; without a minimum length the bounds are not looked at
    (ly:spanner-set-bound! h LEFT left)
    (ly:spanner-set-bound! h RIGHT right)
    (ly:grob-set-property! h 'minimum-length '())
    (t (ly:vowel-transition::set-spacing-rods h))
    (ly:grob-set-property! h 'minimum-length-after-break 2.5)
    (ly:spanner-set-bound! h LEFT left)
    (t (try (lambda () (ly:vowel-transition::set-spacing-rods left))) (try (lambda () (ly:vowel-transition::set-spacing-rods 1)))))

  (ly:set-option 'warning-as-error #f))

(with-grob-factory lyric-tests)
