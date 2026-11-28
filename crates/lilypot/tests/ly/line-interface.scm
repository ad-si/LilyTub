;;; Lines, text and fonts of grobs: Line_interface, Text_interface::print,
;;; Font_interface::get_default_font, Paper_column::print.  See grobs.scm
;;; for how the grobs are made on both sides.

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

(with-grob-factory
 (lambda (make-grob make-grob-from-alist layout)
   (define (item name . props)
     (make-grob-from-alist
      (append props `((meta . ((name . ,name) (classes . (Item)) (interfaces . (grob-interface line-interface))))))))
   (define (line g . coords) (try (lambda () (show (apply ly:line-interface::line g coords)))))

   (ly:set-option 'warning-as-error #t)
   (t (ly:output-def-lookup layout 'line-thickness) (ly:output-def-lookup layout 'blot-diameter))

   ;; ---- plain lines ----
   (let ((g (item 'L)))
     (t (line g 0 0 3 4) (line g 1 2 1 2) (line g 3 4 0 0) (line g -1 1/2 2 -3))
     (ly:grob-set-property! g 'thickness 2.5)
     (t (line g 0 0 3 4))
     (ly:grob-set-property! g 'style 'line)
     (t (line g 0 0 3 4))
     (ly:grob-set-property! g 'style 'none)
     (t (line g 0 0 3 4))
     (ly:grob-set-property! g 'style 'no-such-style)
     (t (line g 0 0 3 4)))
   ;; values of the wrong type, which only an alist lets through
   (let ((g (item 'L '(thickness . thick) '(style . "dashed-line"))))
     (t (line g 0 0 3 4)))
   (t (line 1 0 0 1 1) (line (item 'L) 'a 0 1 1) (line (item 'L) 0 "b" 1 1) (line (item 'L) 0 0 #t 1) (line (item 'L) 0 0 1 '()))

   ;; ---- dashed and dotted lines ----
   (for-each
    (lambda (props)
      (let ((g (apply item 'D props)))
        (t props (line g 0 0 3 4) (line g 0 0 0.2 0) (line g 1 1 1 1) (line g 0 0 10 0) (line g 2 5 -7 1))))
    '(((style . dashed-line))
      ((style . dotted-line))
      ((style . dotted-line) (dash-fraction . 0.9) (dash-period . 0.3))
      ((style . dashed-line) (dash-fraction . 0.7))
      ((style . dashed-line) (dash-fraction . 0))
      ((style . dashed-line) (dash-fraction . 1))
      ((style . dashed-line) (dash-fraction . -3))
      ((style . dashed-line) (dash-fraction . 7))
      ((style . dashed-line) (dash-period . 0.3))
      ((style . dashed-line) (dash-period . 2.5) (dash-fraction . 0.2) (thickness . 3))
      ((style . dashed-line) (dash-period . 100))
      ((style . dashed-line) (dash-period . 0))
      ((style . dashed-line) (dash-period . -1))
      ((style . dashed-line) (dash-period . wide) (dash-fraction . much))))

   ;; ---- zigzag lines ----
   (for-each
    (lambda (props)
      (let ((g (apply item 'Z (cons '(style . zigzag) props))))
        (t props (line g 0 0 3 4) (line g 0 0 0.2 0) (line g 0 0 2 0) (line g 2 5 -1 1) (line g 0 0 0 -2.5))))
    '(()
      ((zigzag-width . 0.75))
      ((zigzag-width . 2) (zigzag-length . 0.5))
      ((zigzag-width . 2) (zigzag-length . 0.4))
      ((zigzag-length . 3) (thickness . 2))
      ((zigzag-width . 10))))

   ;; ---- text ----
   (let ((g (make-grob 'TextScript)))
     (ly:grob-set-property! g 'text "Hello")
     (t (show (ly:text-interface::print g)))
     (ly:grob-set-property! g 'text (markup #:bold "a" #:italic "b"))
     (t (show (ly:text-interface::print g)))
     (ly:grob-set-property! g 'font-size 3)
     (ly:grob-set-property! g 'font-family 'sans)
     (t (show (ly:text-interface::print g)))
     (t (show (ly:text-interface::grob-interpret-markup g "x")) (show (ly:text-interface::grob-interpret-markup g (markup #:musicglyph "clefs.G"))))
     (ly:grob-set-property! g 'text (lambda (grob) "from a callback"))
     (t (show (ly:text-interface::print g)) (ly:grob-property g 'text))
     (ly:grob-set-property! g 'text '())
     (ly:expect-warning "Trying to interpret a non-markup object: ()")
     (t (show (ly:text-interface::print g)))
     (ly:expect-warning "Trying to interpret a non-markup object: 7")
     (t (show (ly:text-interface::grob-interpret-markup g 7)))
     (t (try (lambda () (ly:text-interface::print 1))) (try (lambda () (ly:text-interface::grob-interpret-markup "g" "x")))))
   ;; a text callback that kills the grob
   (let ((g (make-grob 'TextScript)))
     (ly:grob-set-property! g 'text (lambda (grob) (ly:grob-suicide! grob) "gone"))
     (t (show (ly:text-interface::print g)) g))

   ;; ---- the default font ----
   (define (font-of g) (let ((f (ly:grob-default-font g))) (list (ly:font-name f) (clean (ly:font-magnification f)) (ly:font-design-size f))))
   (let ((g (make-grob 'NoteHead)) (h (make-grob 'NoteHead)) (i (make-grob 'TextScript)))
     (t (ly:grob-property-data g 'font) (font-of g) (ly:font-metric? (ly:grob-property-data g 'font)) (eq? (ly:grob-default-font g) (ly:grob-default-font g)))
     (ly:grob-set-property! h 'font-size -3)
     (t (font-of h) (eq? (ly:grob-default-font g) (ly:grob-default-font h)))
     ;; once chosen, the font stays
     (ly:grob-set-property! h 'font-size 2)
     (t (font-of h))
     (ly:grob-set-property! h 'font (ly:grob-default-font g))
     (t (font-of h))
     ;; always a music font
     (ly:grob-set-property! i 'font-encoding 'latin1)
     (ly:grob-set-property! i 'font-family 'sans)
     (ly:grob-set-property! i 'font-size 6)
     (t (font-of i))
     (t (try (lambda () (ly:grob-default-font 'g)))))

   ;; ---- paper columns ----
   (let ((c (make-grob 'PaperColumn)) (d (make-grob 'NonMusicalPaperColumn)) (e (make-grob 'PaperColumn)))
     (t (show (ly:paper-column::print c)))
     (ly:grob-set-property! d 'when (ly:make-moment 3/4 -1/8))
     (ly:grob-set-property! d 'font-size -2)
     (t (show (ly:paper-column::print d)))
     ;; ideal distances count only towards columns in a system, minimum
     ;; distances towards columns in the same system (here: in none)
     (ly:grob-set-object! e 'ideal-distances (list (cons (ly:make-spring 4 1) c) (cons 'no-spring d) (cons (ly:make-spring 4 1) 'no-grob)))
     (ly:grob-set-object! e 'minimum-distances (list (cons c 5.25) (cons 'no-grob 2.0) (cons d 12)))
     (t (show (ly:paper-column::print e)))
     (ly:grob-set-object! e 'minimum-distances (list (cons c 'far)))
     (t (try (lambda () (ly:paper-column::print e)))))

   (ly:set-option 'warning-as-error #f)))
