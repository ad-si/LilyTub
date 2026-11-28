;;; Measure grouping signs, measure spanners and multi-measure rests:
;;; the print callbacks of grobs whose bounds and properties are set by hand.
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

(define (measure-tests make-grob make-grob-from-alist layout)
  (define (make class name interfaces props)
    (make-grob-from-alist
     (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . ,(cons 'grob-interface interfaces))))))))
  (define (item name . props) (make 'Item name '() props))
  (define (column name . props) (make 'Paper_column name '() props))
  (define (at parent x grob)
    (ly:grob-set-parent! grob X parent)
    (ly:grob-translate-axis! grob x X)
    grob)
  (define (bound! spanner left right)
    (ly:spanner-set-bound! spanner LEFT left)
    (ly:spanner-set-bound! spanner RIGHT right)
    spanner)

  (ly:set-option 'warning-as-error #t)

  ;; ---- Measure_grouping::print ----
  (let* ((sys (item 'Sys))
         (lb (at sys 2.0 (item 'L '(X-extent . (-0.5 . 1.0)))))
         (rb (at sys 9.5 (item 'R '(X-extent . (-1.0 . 2.5)))))
         (rb-empty (at sys 7.25 (item 'R))))
    (define (grouping left right . props)
      (let ((g (bound! (make-grob 'MeasureGrouping) left right)))
        (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
        g))
    (t (ly:grob-parent (grouping lb rb) X))
    ;; no style: nothing
    (t (show (ly:measure-grouping::print (grouping lb rb))))
    (t (show (ly:measure-grouping::print (grouping lb rb '(style . bracket)))))
    (t (show (ly:measure-grouping::print (grouping lb rb '(style . triangle)))))
    (t (show (ly:measure-grouping::print (grouping lb rb '(style . bracket) '(height . 0.75) '(thickness . 2.5)))))
    (t (show (ly:measure-grouping::print (grouping lb rb '(style . triangle) '(height . -1.5) '(thickness . 0.5)))))
    (t (show (ly:measure-grouping::print (grouping lb rb '(style . other)))))
    ;; a right bound without extent counts as a point
    (t (show (ly:measure-grouping::print (grouping lb rb-empty '(style . bracket)))))
    (t (show (ly:measure-grouping::print (grouping lb rb-empty '(style . triangle)))))
    ;; the spanner is positioned relative to its left bound
    (t (show (ly:measure-grouping::print (grouping rb lb '(style . bracket)))))
    (let ((g (grouping lb rb '(style . bracket))))
      (ly:grob-translate-axis! g 0.25 X)
      (t (show (ly:measure-grouping::print g)) (show (ly:grob-property g 'stencil)))))

  ;; ---- Measure_spanner::print ----
  (let* ((sys (item 'Sys))
         (c1 (at sys 3.0 (column 'C1)))
         (c2 (at sys 15.5 (column 'C2)))
         (c3 (at sys 30.0 (column 'C3)))
         (align (at c3 0.0 (item 'BreakAlignment '(X-extent . (-1.25 . 2.0))))))
    (define (measure-spanner left right . props)
      (let ((g (bound! (make-grob 'MeasureSpanner) left right)))
        (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
        g))
    (ly:grob-set-object! c3 'break-alignment align)
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(bracket-visibility . #t)))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(bracket-visibility . #t) '(direction . -1)))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(bracket-visibility . #t) '(text . "12")))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(text . "12")))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(bracket-visibility . #f) '(text . "12")))))
    (t (show (ly:measure-spanner::print
              (measure-spanner c1 c2 '(bracket-visibility . #t) `(text . ,(make-bold-markup "a b")) '(edge-height . (1.5 . 0.25))
                               '(bracket-flare . (0.5 . 0.25)) '(shorten-pair . (0.5 . -0.5))))))
    (t (show (ly:measure-spanner::print (measure-spanner c1 c2 '(bracket-visibility . #t) '(style . dashed-line)))))
    (t (show (ly:measure-spanner::print
              (measure-spanner c1 c2 '(bracket-visibility . #t) '(connect-to-neighbor . (#t . #f)) '(break-overshoot . (0.5 . 1.0))))))
    ;; alignment on the break alignment of a column, and on nothing
    (t (show (ly:measure-spanner::print (measure-spanner c1 c3 '(bracket-visibility . #t) '(spacing-pair . (staff-bar . break-alignment))))))
    (t (show (ly:measure-spanner::print (measure-spanner c3 c1 '(bracket-visibility . #t) '(spacing-pair . (break-alignment . staff-bar))))))
    (t (show (ly:measure-spanner::print (measure-spanner c2 c1 '(bracket-visibility . #t) '(spacing-pair . ()))))))

  ;; ---- Multi_measure_rest ----
  (let* ((sys (item 'Sys))
         (c1 (at sys 3.0 (column 'C1)))
         (c2 (at sys 23.5 (column 'C2)))
         (c3 (at sys 40.0 (column 'C3)))
         (i1 (at c1 1.5 (item 'I1)))
         (i3 (at c3 -0.5 (item 'I3)))
         (align (at c3 0.0 (item 'BreakAlignment '(X-extent . (-1.25 . 2.0))))))
    (define (mm-rest left right . props)
      (let ((g (bound! (make-grob 'MultiMeasureRest) left right)))
        (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
        g))
    (ly:grob-set-object! c3 'break-alignment align)
    ;; no measure count: nothing
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2))) (ly:multi-measure-rest::height (mm-rest c1 c2)))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2 '(measure-count . 0)))))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2 '(measure-count . -3)))))
    ;; more measures than expand-limit: the big rest
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2 '(measure-count . 11)))))
    (t (clean (ly:multi-measure-rest::height (mm-rest c1 c2 '(measure-count . 11)))))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2 '(measure-count . 2) '(expand-limit . 1) '(thick-thickness . 4) '(hair-thickness . 1.25)))))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c3 '(measure-count . 11)))))
    (t (show (ly:multi-measure-rest::print (mm-rest c3 c1 '(measure-count . 11)))))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c3 '(measure-count . 11) '(spacing-pair . (staff-bar . break-alignment))))))
    (t (show (ly:multi-measure-rest::print (mm-rest c1 c2 '(measure-count . 11) '(spacing-pair . ())))))
    ;; bounds that are items in columns
    (t (show (ly:multi-measure-rest::print (mm-rest i1 i3 '(measure-count . 11)))))
    (t (show (ly:multi-measure-rest::print (mm-rest i3 i1 '(measure-count . 11)))))
    ;; the stencil property and the extents derived from it
    (let ((g (mm-rest c1 c2 '(measure-count . 50))))
      (t (show (ly:grob-property g 'stencil)) (clean (ly:grob-property g 'Y-extent)) (clean (ly:grob-extent g g Y))
         (clean (ly:grob-extent g g X))))
    ;; the width of the symbol alone
    (let ((g (mm-rest c1 c2 '(measure-count . 50))))
      (t (show (ly:multi-measure-rest::print g))))
    ;; argument and property checks
    (t (try (lambda () (ly:multi-measure-rest::print c1))) (try (lambda () (ly:multi-measure-rest::height 'x)))
       (try (lambda () (ly:multi-measure-rest::set-spacing-rods c1))) (try (lambda () (ly:multi-measure-rest::set-text-rods 1))))
    (t (try (lambda () (ly:multi-measure-rest::height (mm-rest c1 c2 '(measure-count . 3) '(expand-limit . ()))))))
    ;; rods of a rest without bounds
    (let ((g (make-grob 'MultiMeasureRest)))
      (ly:expect-warning "Multi measure rest seems misplaced.")
      (t (ly:multi-measure-rest::set-spacing-rods g))
      (ly:grob-set-property! g 'measure-count 11)
      (ly:expect-warning "Multi measure rest seems misplaced.")
      (t (ly:multi-measure-rest::set-spacing-rods g))))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory measure-tests)
