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

;;; Clusters: the stencil of a cluster spanner over hand-placed beacons,
;;; and the height of the beacons.  The grobs have no staff symbol, so a
;;; staff space is 1.

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (bare class name)
     (make-grob-from-alist `((meta . ((name . ,name) (classes . (,class)) (interfaces . (grob-interface)))))))
   (define root (bare 'Item 'Root))
   ;; A paper column at X position x below the root.
   (define (column x)
     (let ((c (bare 'Paper_column 'Column)))
       (ly:grob-set-parent! c 0 root)
       (ly:grob-set-parent! c 1 root)
       (ly:grob-translate-axis! c x 0)
       c))
   ;; A cluster with a beacon for each of specs: (x positions) or (x positions y-offset).
   (define (cluster specs . props)
     (let ((sp (make-grob 'ClusterSpanner)))
       (ly:grob-set-parent! sp 1 root)
       (for-each (lambda (p) (ly:grob-set-property! sp (car p) (cdr p))) props)
       (for-each
        (lambda (spec)
          (let ((col (column (car spec))) (beacon (make-grob 'ClusterSpannerBeacon)))
            (ly:grob-set-parent! beacon 0 col)
            (ly:grob-set-parent! beacon 1 root)
            (ly:grob-set-property! beacon 'positions (cadr spec))
            (if (pair? (cddr spec)) (ly:grob-translate-axis! beacon (caddr spec) 1))
            (ly:pointer-group-interface::add-grob sp 'columns beacon)))
        specs)
       (ly:spanner-set-bound! sp LEFT (column 1))
       (ly:spanner-set-bound! sp RIGHT (column 30))
       sp))
   (define three '((2 (-2 . 2)) (6 (0 . 5)) (11 (-4 . -1))))
   (ly:set-option 'warning-as-error #t)

   ;; ---- beacons ----
   (for-each
    (lambda (positions)
      (let ((b (make-grob 'ClusterSpannerBeacon)))
        (ly:grob-set-property! b 'positions positions)
        (t positions (ly:cluster-beacon::height b) (ly:grob-extent b b 1))))
    '((-2 . 2) (0 . 0) (3 . 7.5) (4 . 1) () (-1/2 . 3)))
   (t (try (lambda () (ly:cluster-beacon::height 1))))

   ;; ---- the styles ----
   (for-each
    (lambda (style)
      (t style (show (ly:cluster::print (cluster three `(style . ,style))))
         (show (ly:cluster::print (cluster '((2 (-2 . 2))) `(style . ,style))))
         (show (ly:cluster::print (cluster '((2 (-2 . 2)) (5 (1 . 1))) `(style . ,style))))))
    '(ramp leftsided-stairs rightsided-stairs centered-stairs))
   (t (show (ly:grob-property (cluster three) 'stencil)) (ly:grob-property (cluster three) 'style))
   (for-each
    (lambda (style)
      (t style (show (ly:cluster::print (cluster three `(style . ,style) '(padding . 0.5))))
         (show (ly:cluster::print (cluster '((3 (0 . 1) 2) (4 (0 . 1) -2.5) (9 (-3 . 3)) (9.5 (-1 . 2) 10) (20 (1 . 0))) `(style . ,style))))))
    '(ramp leftsided-stairs rightsided-stairs centered-stairs))
   ;; the spanner's own offset is subtracted
   (let ((sp (cluster three)))
     (ly:grob-translate-axis! sp 3 1)
     (t (show (ly:cluster::print sp))))
   ;; unknown styles, no style, no columns
   (let ((sp (cluster three '(style . zigzag))))
     (ly:expect-warning "unknown cluster style `zigzag'")
     (t (show (ly:cluster::print sp)) sp))
   (let ((sp (cluster three '(style . ()))))
     (ly:expect-warning "ClusterSpanner.style should be defined as a symbol.")
     (t (show (ly:cluster::print sp)) sp))
   (let ((sp (cluster '())))
     (ly:expect-warning "junking empty cluster")
     (t (ly:cluster::print sp) sp))
   ;; cross-staff: whether the common Y refpoint is the spanner's Y parent
   (let ((sp (cluster three)) (lone (cluster '())) (other (cluster three)) (elsewhere (make-grob 'ClusterSpannerBeacon)))
     (ly:pointer-group-interface::add-grob other 'columns elsewhere)
     (t (ly:cluster::calc-cross-staff sp) (ly:grob-property sp 'cross-staff) (ly:cluster::calc-cross-staff lone)
        (ly:cluster::calc-cross-staff other)))
   (t (try (lambda () (ly:cluster::print 1))) (try (lambda () (ly:cluster::print root))) (try (lambda () (ly:cluster::calc-cross-staff 'x))))

   (ly:set-option 'warning-as-error #f)))
