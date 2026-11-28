;;; Lyric hyphens and the extenders of figured bass: callbacks that measure
;;; the extents of other grobs through the axis group interface.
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

(define (hyphen-tests make-grob make-grob-from-alist layout)
  (define (make class name interfaces props)
    (make-grob-from-alist
     (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . ,(cons 'grob-interface interfaces))))))))
  (define (item name . props) (make 'Item name '() props))
  (define (at parent x grob)
    (ly:grob-set-parent! grob X parent)
    (ly:grob-translate-axis! grob x X)
    grob)

  (ly:set-option 'warning-as-error #t)

  ;; ---- Lyric_hyphen::print ----
  (let* ((sys (item 'Sys)))
    ;; A hyphen between two syllables `distance` apart.
    (define (hyphen distance . props)
      (let ((g (make-grob 'LyricHyphen))
            (left (at sys 2.0 (item 'L '(X-extent . (-1.0 . 1.5)))))
            (right (at sys (+ 3.5 distance 0.75) (item 'R '(X-extent . (-0.75 . 2.0))))))
        (ly:spanner-set-bound! g LEFT left)
        (ly:spanner-set-bound! g RIGHT right)
        (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
        g))
    (define (print distance . props) (t distance (show (ly:lyric-hyphen::print (apply hyphen distance props)))))
    (for-each print '(4.0 1.0 0.8 0.7 0.5 0.44 0.43 0.3 0.0 -1.0 10.0 14.9 15.0 15.1 25.0 40.0))
    (print 4.0 '(thickness . 2.5) '(height . 1.0) '(length . 1.5))
    (print 4.0 '(font-size . 3))
    (print 4.0 '(font-size . -4.5) '(height . 0.3))
    (print 12.0 '(dash-period . 3.0))
    (print 12.0 '(dash-period . 0.25))
    (print 12.0 '(dash-period . 2.5) '(length . 1.0) '(padding . 1.25))
    (print 0.5 '(minimum-length . 0.1))
    (print 0.5 '(minimum-length . 0.45))
    (print 0.6 '(padding . 0.25))
    (print 0.6 '(padding . 0.0))
    ;; whiteout
    (print 4.0 '(whiteout . 2))
    (print 4.0 '(whiteout . #t))
    (print 4.0 '(whiteout . 0))
    (print 12.0 '(dash-period . 5.0) '(whiteout . 1.5) '(whiteout-color . "red"))
    (print 4.0 '(whiteout . 1.5) '(whiteout-color . (0.25 0.5 0.75)))
    (print 4.0 '(whiteout . 1.5) '(whiteout-color . (0.25 0.5 0.75 0.125)))
    ;; bounds without extent, and a translated hyphen
    (let ((g (make-grob 'LyricHyphen)))
      (ly:spanner-set-bound! g LEFT (at sys 1.0 (item 'L)))
      (ly:spanner-set-bound! g RIGHT (at sys 6.5 (item 'R)))
      (t (show (ly:lyric-hyphen::print g))))
    (let ((g (hyphen 4.0)))
      (ly:grob-translate-axis! g 0.5 X)
      (t (show (ly:grob-property g 'stencil)) (clean (ly:grob-extent g g X)) (clean (ly:grob-extent g g Y))))
    ;; a bound that is a group: the elements with a bound alignment
    ;; interface count
    (let* ((g (make-grob 'LyricHyphen))
           (left (at sys 2.0 (item 'L '(X-extent . (-1.0 . 1.5)))))
           (group (at sys 10.0 (make 'Item 'Group '(axis-group-interface)
                                     '((X-extent . (-5.0 . 5.0)) (bound-alignment-interfaces . (rhythmic-head-interface))))))
           (head (at group 1.0 (make 'Item 'Head '(rhythmic-head-interface) '((X-extent . (0.0 . 1.25))))))
           (other (at group -2.0 (item 'Other '(X-extent . (0.0 . 1.0))))))
      (ly:pointer-group-interface::add-grob group 'elements other)
      (ly:pointer-group-interface::add-grob group 'elements head)
      (ly:spanner-set-bound! g LEFT left)
      (ly:spanner-set-bound! g RIGHT group)
      (t (show (ly:lyric-hyphen::print g)))))

  ;; ---- Figured_bass_continuation::center_on_figures ----
  (let* ((staff (item 'Staff))
         (column (item 'Column))
         (me (make-grob 'BassFigureContinuation)))
    (define (figure y . props)
      (let ((g (apply item 'Figure props)))
        (ly:grob-set-parent! g Y column)
        (ly:grob-translate-axis! g y Y)
        g))
    (ly:grob-set-parent! column Y staff)
    (ly:grob-translate-axis! column 3.0 Y)
    (ly:grob-set-parent! me Y staff)
    (ly:grob-translate-axis! me -1.5 Y)
    (t (ly:figured-bass-continuation::center-on-figures me))
    (ly:pointer-group-interface::add-grob me 'figures (figure 1.0))
    (t (ly:figured-bass-continuation::center-on-figures me))
    (ly:pointer-group-interface::add-grob me 'figures (figure 2.0 '(Y-extent . (-0.5 . 1.25))))
    (t (ly:figured-bass-continuation::center-on-figures me))
    (ly:pointer-group-interface::add-grob me 'figures (figure -4.0 '(Y-extent . (0.0 . 1.0))))
    (ly:pointer-group-interface::add-grob me 'figures (figure 40.0 '(Y-extent . (0.0 . 1.0)) '(cross-staff . #t)))
    (t (ly:figured-bass-continuation::center-on-figures me))
    ;; the continuation itself may be the common reference point
    (let ((me (make-grob 'BassFigureContinuation))
          (fig (item 'Figure '(Y-extent . (1.0 . 2.5)))))
      (ly:grob-set-parent! fig Y me)
      (ly:grob-translate-axis! fig 0.25 Y)
      (ly:pointer-group-interface::add-grob me 'figures fig)
      (t (ly:figured-bass-continuation::center-on-figures me))))

  (ly:set-option 'warning-as-error #f))

(with-grob-factory hyphen-tests)
