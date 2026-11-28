;;; Balloons: the stencil and the extents of a text balloon around a host grob
;;; (lily/balloon.cc).  The grobs are made as in grobs.scm; they have no staff
;;; symbol.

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

(define (balloon-tests make-grob make-grob-from-alist layout)
  ;; BalloonText can be an item or a spanner; the engraver chooses.  Here
  ;; it is an item.
  (define balloon-alist
    (let* ((description (assq-ref all-grob-descriptions 'BalloonText))
           (meta (map (lambda (entry) (if (eq? (car entry) 'classes) '(classes . (Item)) entry)) (assq-ref description 'meta))))
      (append (list (cons 'meta meta))
              (filter (lambda (entry) (not (eq? (car entry) 'meta))) description)
              (ly:output-def-lookup layout 'property-defaults))))
  (define (host x-extent y-extent)
    (make-grob-from-alist
     `((X-extent . ,x-extent) (Y-extent . ,y-extent) (meta . ((name . Host) (classes . (Item)) (interfaces . (grob-interface)))))))
  (define (balloon the-host x y . props)
    (let ((g (make-grob-from-alist balloon-alist)))
      (if the-host
          (begin
            (ly:grob-set-object! g 'sticky-host the-host)
            (ly:grob-set-parent! g 0 the-host)
            (ly:grob-set-parent! g 1 the-host)))
      (ly:grob-set-property! g 'text "note")
      (ly:grob-set-property! g 'X-offset x)
      (ly:grob-set-property! g 'Y-offset y)
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      g))
  (define (all g)
    (list (show (ly:balloon-interface::print g)) (clean (ly:balloon-interface::width g)) (clean (ly:balloon-interface::pure-height g 0 1))))

  (ly:set-option 'warning-as-error #t)

  (let ((h (host '(-0.5 . 1.5) '(-1 . 2))))
    ;; the eight directions and the centre
    (for-each
     (lambda (x)
       (for-each (lambda (y) (t x y (all (balloon h x y)))) '(-3 0 2.5)))
     '(-2 0 4))
    ;; properties
    (t (all (balloon h 2 3 '(annotation-balloon . #f))))
    (t (all (balloon h 2 3 '(annotation-line . #f))))
    (t (all (balloon h 2 3 '(annotation-balloon . #f) '(annotation-line . #f))))
    (t (all (balloon h 2 3 '(padding . 0.6) '(thickness . 2.5))))
    (t (all (balloon h 2 3 '(padding . 0))))
    (t (all (balloon h 2 3 '(text-alignment-X . 0) '(text-alignment-Y . 1))))
    (t (all (balloon h 2 3 '(X-attachment . -1) '(Y-attachment . 0.5))))
    (t (all (balloon h -2 3 '(text-alignment-X . -0.5) '(X-attachment . 0) '(text-alignment-Y . -1) '(Y-attachment . -1))))
    (t (all (balloon h 2 -3 '(style . dashed-line) '(dash-period . 0.5))))
    (t (all (balloon h 2 -3 '(style . zigzag))))
    (t (all (balloon h 2 -3 '(style . none))))
    (ly:expect-warning "Trying to interpret a non-markup object: ()")
    (ly:expect-warning "Trying to interpret a non-markup object: ()")
    (ly:expect-warning "Trying to interpret a non-markup object: ()")
    (t (all (balloon h 2 3 '(text . ()))))
    (t (all (balloon h 2 3 '(font-size . -3) '(font-series . bold))))
    (let ((g (balloon h 2 3)))
      (ly:grob-set-property! g 'text (make-column-markup '("two" "lines")))
      (t (all g)))
    ;; the extent properties
    (let ((g (balloon h 1.5 -2.5)))
      (t (clean (ly:grob-extent g g 0)) (clean (ly:grob-extent g h 0)) (clean (ly:grob-pure-height g g 0 1))
         (clean (ly:grob-extent g g 1)) (show (ly:grob-property g 'stencil))))
    (t (try (lambda () (ly:balloon-interface::pure-height (balloon h 2 3) -1 1)))
       (try (lambda () (ly:balloon-interface::pure-height (balloon h 2 3) 0 'x)))
       (try (lambda () (ly:balloon-interface::pure-height (balloon h 2 3) 0 1.0)))))
  ;; hosts without extent
  (let ((h (host '(+inf.0 . -inf.0) '(+inf.0 . -inf.0))) (k (host '(1 . 1) '(0 . 0))))
    (ly:grob-translate-axis! h 5 0)
    (t (all (balloon h 2 3)))
    (t (all (balloon k -2 -3))))
  ;; no host
  (let ((g (balloon #f 2 3)))
    (ly:expect-warning "sticky grob without host")
    (t (show (ly:balloon-interface::print g)))
    (ly:expect-warning "sticky grob without host")
    (t (ly:balloon-interface::width g))
    (ly:expect-warning "sticky grob without host")
    (t (ly:balloon-interface::pure-height g 'x 'y)))
  (t (try (lambda () (ly:balloon-interface::print 1))) (try (lambda () (ly:balloon-interface::width 'x)))
     (try (lambda () (ly:balloon-interface::pure-height "g" 0 1))))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory balloon-tests)
