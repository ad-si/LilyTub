;;; Melody spanners: the directions of neutral stems, interpolated from
;;; their neighbours.  See grobs.scm for how the grobs are made.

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

(define (melody-tests make-grob make-grob-from-alist layout)
  (define (item name . props)
    (make-grob-from-alist
     (append props `((meta . ((name . ,name) (classes . (Item)) (interfaces . (grob-interface))))))))

  ;; Makes a melody item with a stem for each default direction, asks for
  ;; the neutral direction of the stems numbered in `asked` in that order,
  ;; and shows the answers and what was stored in all stems.
  (define (melody dirs asked . props)
    (let* ((me (make-grob 'MelodyItem))
           (stems (map (lambda (d) (item 'Stem `(default-direction . ,d))) dirs)))
      (for-each (lambda (p) (ly:grob-set-property! me (car p) (cdr p))) props)
      (for-each (lambda (s)
                  (ly:pointer-group-interface::add-grob me 'stems s)
                  (ly:grob-set-object! s 'melody-spanner me))
                stems)
      (let ((answers (map (lambda (i) (ly:melody-spanner::calc-neutral-stem-direction (list-ref stems i))) asked)))
        (t dirs asked answers (map (lambda (s) (ly:grob-property-data s 'neutral-direction)) stems)))))

  (ly:set-option 'warning-as-error #t)

  (melody '(1 0 0 1) '(1))
  (melody '(1 0 0 1) '(2))
  (melody '(-1 0 0 -1) '(1 2))
  (melody '(1 0 -1) '(1))
  (melody '(-1 0 1) '(1))
  (melody '(1 0 -1) '(1) '(neutral-direction . 1))
  (melody '(0 0 1) '(0))
  (melody '(0 0 1) '(1))
  (melody '(0 0 -1) '(1 0 2))
  (melody '(1 0 0) '(1))
  (melody '(-1 0 0) '(2))
  (melody '(0 0 0) '(1))
  (melody '(0 0 0) '(0) '(neutral-direction . 1))
  (melody '(0) '(0))
  (melody '(0) '(0) '(neutral-direction . 0))
  (melody '(1) '(0))
  (melody '(1 -1 1) '(1))
  (melody '(-1 0 0 1 0 -1 0) '(4))
  (melody '(-1 0 0 1 0 -1 0) '(1 6))
  (melody '(1 0 1 0 -1 0 -1 0 0 1 0) '(3 10))
  (melody '(0 1 0 1 1 0 -1 -1 0) '(0 2 5 8))
  ;; a stem without melody item, with a dead one, and other arguments
  (let ((lone (item 'Stem '(default-direction . 0)))
        (orphan (item 'Stem '(default-direction . 0)))
        (me (make-grob 'MelodyItem)))
    (ly:grob-set-object! orphan 'melody-spanner me)
    (ly:pointer-group-interface::add-grob me 'stems orphan)
    (ly:grob-suicide! me)
    (t (ly:melody-spanner::calc-neutral-stem-direction lone) (ly:melody-spanner::calc-neutral-stem-direction orphan)
       (try (lambda () (ly:melody-spanner::calc-neutral-stem-direction 1)))))
  ;; the callback as it is installed: asking one stem settles its neighbours
  (let* ((me (make-grob 'MelodyItem))
         (stems (map (lambda (d) (item 'Stem `(default-direction . ,d))) '(1 0 0 0 1))))
    (for-each (lambda (s)
                (ly:pointer-group-interface::add-grob me 'stems s)
                (ly:grob-set-object! s 'melody-spanner me)
                (ly:grob-set-property! s 'neutral-direction ly:melody-spanner::calc-neutral-stem-direction))
              stems)
    (t (ly:grob-property (list-ref stems 2) 'neutral-direction)
       (map (lambda (s) (let ((d (ly:grob-property-data s 'neutral-direction))) (if (procedure? d) 'callback d))) stems)
       (ly:grob-property (list-ref stems 0) 'neutral-direction)))

  (ly:set-option 'warning-as-error #f))

(with-grob-factory melody-tests)
