;;; Ligature heads: the stencils of mensural and vaticana ligature primitives
;;; (lily/mensural-ligature.cc, lily/vaticana-ligature.cc, lily/kievan-ligature.cc).
;;; The grobs are made as in grobs.scm; they have no staff symbol.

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

(define (ligature-tests make-grob make-grob-from-alist layout)
  (define (head . props)
    (let ((g (make-grob 'NoteHead)))
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      g))
  (define (mensural . props) (show (ly:mensural-ligature::brew-ligature-primitive (apply head props))))
  (define (vaticana . props) (show (ly:vaticana-ligature::brew-ligature-primitive (apply head props))))

  (ly:set-option 'warning-as-error #t)

  ;; ---- the ligature grobs draw nothing themselves ----
  (t (ly:mensural-ligature::print (make-grob 'MensuralLigature)) (ly:vaticana-ligature::print (make-grob 'VaticanaLigature))
     (ly:kievan-ligature::print (make-grob 'KievanLigature)) (ly:kievan-ligature::print 1))

  ;; ---- mensural: single heads ----
  (ly:expect-warning "Mensural_ligature: undefined primitive -> ignoring grob")
  (t (mensural))
  (t (mensural '(primitive . 0)))
  (for-each
   (lambda (primitive)
     (t primitive (mensural `(primitive . ,primitive)))
     (t primitive 'black (mensural `(primitive . ,primitive) '(style . blackpetrucci)))
     (t primitive 'semi (mensural `(primitive . ,primitive) '(style . semipetrucci))))
   '(#x10 #x20 #x40))
  ;; stems on the left, joins and stems on the right
  (for-each
   (lambda (primitive) (t primitive (mensural `(primitive . ,primitive))))
   '(#x11 #x12 #x13 #x21 #x22 #x14 #x18 #x1c #x24 #x28 #x15 #x1a #x41 #x48))
  (t (mensural '(primitive . #x10) '(thickness . 0.2) '(head-width . 1.5) '(staff-position . 3)))
  (for-each
   (lambda (delta)
     (t 'join delta (mensural '(primitive . #x10) '(add-join . #t) `(delta-position . ,delta)))
     (t 'join delta 'longa (mensural '(primitive . #x20) '(add-join . #t) `(delta-position . ,delta)))
     (t 'join delta 'down (mensural '(primitive . #x18) '(add-join . #t) `(delta-position . ,delta)))
     (t 'join delta 'up (mensural '(primitive . #x14) '(add-join . #t) `(delta-position . ,delta) '(thickness . 0.3))))
   '(1 4 -1 -3))
  (ly:expect-warning "Mensural_ligature: (join_right == 0)")
  (t (mensural '(primitive . #x10) '(add-join . #t) '(delta-position . 0)))
  (t (try (lambda () (mensural '(primitive . #x10) '(add-join . #t)))))
  ;; more than one shape at a time
  (ly:expect-warning "Mensural_ligature: unexpected case fall-through")
  (t (mensural '(primitive . #x30)))
  (ly:expect-warning "Mensural_ligature: unexpected case fall-through")
  (t (mensural '(primitive . #x180)))
  ;; stems only
  (t (mensural '(primitive . #x01)) (mensural '(primitive . #x04)))

  ;; ---- mensural: flexae ----
  (for-each
   (lambda (primitive)
     (t primitive (mensural `(primitive . ,primitive)))
     (for-each
      (lambda (interval)
        (t primitive interval (mensural `(primitive . ,primitive) `(flexa-interval . ,interval)))
        (t primitive interval 'black (mensural `(primitive . ,primitive) `(flexa-interval . ,interval) '(style . blackpetrucci)))
        (t primitive interval 'wide
           (mensural `(primitive . ,primitive) `(flexa-interval . ,interval) '(flexa-width . 3.5) '(thickness . 0.2) '(head-width . 1.2))))
      '(1 -1 2 -4 0)))
   '(#x80 #x100))
  (t (mensural '(primitive . #x81) '(flexa-interval . -2)) (mensural '(primitive . #x108) '(flexa-interval . -2))
     (mensural '(primitive . #x100) '(flexa-interval . 3) '(add-join . #t) '(delta-position . -2)))

  ;; ---- vaticana ----
  (ly:expect-warning "Vaticana_ligature: undefined glyph-name -> ignoring grob")
  (t (vaticana '(glyph-name . ())))
  (for-each
   (lambda (name) (t name (vaticana `(glyph-name . ,name))))
   '("vaticana.punctum" "vaticana.inclinatum" "vaticana.quilisma" "vaticana.plica" "vaticana.reverse.plica" "vaticana.epiphonus"
     "vaticana.cephalicus" "vaticana.linea.punctum" "solesmes.incl.parvum" "nonexistent" ""))
  (t (vaticana '(glyph-name . "") '(flexa-width . 3)) (vaticana '(glyph-name . "vaticana.punctum") '(head-x-offset . 0.7)))
  ;; flexa shapes
  (for-each
   (lambda (height)
     (t 'flexa height (vaticana '(glyph-name . "flexa") `(flexa-height . ,height)))
     (t 'flexa height 'wide (vaticana '(glyph-name . "flexa") `(flexa-height . ,height) '(flexa-width . 3.2) '(thickness . 2))))
   '(-1 -2 -3 -5))
  (ly:expect-warning "ascending vaticana style flexa")
  (t (vaticana '(glyph-name . "flexa") '(flexa-height . 2)))
  (ly:expect-warning "ascending vaticana style flexa")
  (t (vaticana '(glyph-name . "flexa") '(flexa-height . 0)))
  (ly:expect-warning "Vaticana_ligature: flexa-height undefined; assuming 0")
  (ly:expect-warning "ascending vaticana style flexa")
  (t (vaticana '(glyph-name . "flexa")))
  ;; caudae, stems and joins
  (for-each
   (lambda (delta)
     (t 'cauda delta (vaticana '(glyph-name . "vaticana.punctum") '(add-cauda . #t) `(delta-position . ,delta)))
     (t 'join delta (vaticana '(glyph-name . "vaticana.punctum") '(add-join . #t) `(delta-position . ,delta) '(thickness . 1.5)))
     (t 'all delta
        (vaticana '(glyph-name . "vaticana.punctum") '(add-cauda . #t) '(add-stem . #t) '(add-join . #t) `(delta-position . ,delta)
                  '(staff-position . 2))))
   '(-1 -2 -3 -4 -7))
  (t 'stem (vaticana '(glyph-name . "vaticana.punctum") '(add-stem . #t)))
  (t 'join (vaticana '(glyph-name . "vaticana.punctum") '(add-join . #t) '(delta-position . 3))
     (vaticana '(glyph-name . "") '(add-join . #t) '(delta-position . -2)))
  (ly:expect-warning "flexa cauda: invalid delta_pitch; assuming -1")
  (t (vaticana '(glyph-name . "vaticana.punctum") '(add-cauda . #t)))
  (ly:expect-warning "flexa cauda: invalid delta_pitch; assuming -1")
  (t (vaticana '(glyph-name . "vaticana.punctum") '(add-cauda . #t) '(delta-position . 2)))
  (ly:expect-warning "Vaticana_ligature: zero join (delta_pitch == 0)")
  (t (vaticana '(glyph-name . "vaticana.punctum") '(add-join . #t)))
  (t (try (lambda () (ly:mensural-ligature::brew-ligature-primitive 1))) (try (lambda () (ly:vaticana-ligature::brew-ligature-primitive 'x))))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory ligature-tests)
