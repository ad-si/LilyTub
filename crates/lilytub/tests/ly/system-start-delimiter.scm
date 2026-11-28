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

;;; System start delimiters: the stencils of the four styles for hand-made
;;; staves (spanners with a fixed height).  The grobs have no staff symbol,
;;; so a staff space is 1.

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (bare class name . props)
     (make-grob-from-alist (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . (grob-interface))))))))
   (define root (bare 'Item 'Root))
   (define left (bare 'Paper_column 'Left))
   (define right (bare 'Paper_column 'Right))
   (define other-left (bare 'Paper_column 'OtherLeft))
   ;; A spanner with the given Y extent at the given Y offset.
   (define (staff extent offset bound)
     (let ((sp (bare 'Spanner 'Staff `(Y-extent . ,extent))))
       (ly:grob-set-parent! sp 1 root)
       (ly:grob-translate-axis! sp offset 1)
       (ly:spanner-set-bound! sp LEFT bound)
       (ly:spanner-set-bound! sp RIGHT right)
       sp))
   (define (delimiter name staves . props)
     (let ((sp (make-grob name)))
       (ly:grob-set-parent! sp 1 root)
       (for-each (lambda (p) (ly:grob-set-property! sp (car p) (cdr p))) props)
       (for-each (lambda (st) (ly:pointer-group-interface::add-grob sp 'elements st)) staves)
       (ly:spanner-set-bound! sp LEFT left)
       (ly:spanner-set-bound! sp RIGHT right)
       sp))
   (define (two-staves) (list (staff '(-2 . 2) 0 left) (staff '(-2 . 2) -9 left)))
   (define (print-of sp) (let ((s (ly:system-start-delimiter::print sp))) (list (show s) sp)))
   (ly:set-option 'warning-as-error #t)

   (for-each
    (lambda (name)
      (t name (print-of (delimiter name (two-staves)))
         (ly:grob-property (delimiter name (two-staves)) 'style) (ly:grob-property (delimiter name (two-staves)) 'collapse-height)))
    '(SystemStartBar SystemStartBrace SystemStartBracket SystemStartSquare))
   ;; every style on one kind of grob, with other heights
   (for-each
    (lambda (style)
      (t style (print-of (delimiter 'SystemStartBar (two-staves) `(style . ,style) '(collapse-height . 1)))
         (print-of (delimiter 'SystemStartBar (list (staff '(-1 . 3.5) 2 left) (staff '(-2 . 2) 25 left) (staff '(0 . 1) -30 left))
                              `(style . ,style)))))
    '(bar-line brace bracket line-bracket none))
   (t (print-of (delimiter 'SystemStartBar (two-staves) '(thickness . 4)))
      (print-of (delimiter 'SystemStartSquare (two-staves) '(thickness . 4)))
      (print-of (delimiter 'SystemStartBracket (two-staves) '(thickness . 1)))
      (print-of (delimiter 'SystemStartBracket (two-staves) '(font-size . 3)))
      (print-of (delimiter 'SystemStartBrace (two-staves) '(font-size . 3))))
   ;; staves that do not start at the delimiter's left bound, items and empty staves do not count
   (t (print-of (delimiter 'SystemStartBar (list (staff '(-2 . 2) 0 left) (staff '(-2 . 2) -9 other-left) (staff '(-2 . 2) 20 left)
                                                   (staff '(+inf.0 . -inf.0) 50 left) root)
                           '(collapse-height . 1))))
   ;; collapsing: no staves, a single staff, heights up to the collapse height
   (t (print-of (delimiter 'SystemStartBar '())) (print-of (delimiter 'SystemStartBar (list (staff '(+inf.0 . -inf.0) 0 left))))
      (print-of (delimiter 'SystemStartBar (list (staff '(-2 . 2) 0 left))))
      (print-of (delimiter 'SystemStartBrace (list (staff '(-2 . 2) 0 left))))
      (print-of (delimiter 'SystemStartBracket (list (staff '(-2 . 2) 0 left))))
      (print-of (delimiter 'SystemStartBar (two-staves) '(collapse-height . 13)))
      (print-of (delimiter 'SystemStartBar (two-staves) '(collapse-height . 12.99)))
      (print-of (delimiter 'SystemStartBar (list (staff '(-2 . 2) 0 left)) '(collapse-height . -1))))

   (ly:set-option 'warning-as-error #f)))
