;;; Clefs, clef modifiers, key signatures and chord names (lily/clef.cc,
;;; lily/clef-modifier.cc, lily/key-signature-interface.cc, lily/chord-name.cc).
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

(define (clef-key-tests make-grob make-grob-from-alist layout)
  (define (grob name . props)
    (let ((g (make-grob name)))
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      g))

  (ly:set-option 'warning-as-error #t)

  ;; ---- clef glyph names ----
  (t (ly:clef::calc-glyph-name (grob 'Clef '(glyph . "clefs.G")))
     (ly:clef::calc-glyph-name (grob 'Clef '(glyph . "clefs.G") '(non-default . #t)))
     (ly:clef::calc-glyph-name (grob 'Clef '(glyph . "clefs.F") '(non-default . #t) '(full-size-change . #t)))
     (ly:clef::calc-glyph-name (grob 'Clef '(glyph . "clefs.C") '(full-size-change . #t)))
     (ly:clef::calc-glyph-name (grob 'CueClef '(glyph . "") '(non-default . #t))))
  (let ((g (grob 'Clef)))
    (t (ly:clef::calc-glyph-name g) g (ly:grob-property g 'glyph-name 'dead)))
  (let ((g (grob 'Clef '(glyph . "clefs.C") '(non-default . #t))))
    (t (ly:grob-property g 'glyph-name) (ly:grob-property g 'glyph-name)))

  ;; ---- clef stencils ----
  (for-each
   (lambda (glyph) (t glyph (show (ly:clef::print (grob 'Clef `(glyph-name . ,glyph))))))
   '("clefs.G" "clefs.G_change" "clefs.F" "clefs.C" "clefs.percussion" "clefs.mensural.c" "clefs.vaticana.do" "noteheads.s2"))
  (ly:expect-warning "clef `' not found")
  (t (show (ly:clef::print (grob 'Clef '(glyph-name . "")))))
  (t (show (ly:clef::print (grob 'Clef '(glyph . "clefs.F") '(non-default . #t))))
     (show (ly:clef::print (grob 'Clef '(glyph . "clefs.F") '(font-size . -3)))))
  (ly:expect-warning "clef `clefs.nonexistent' not found")
  (t (show (ly:clef::print (grob 'Clef '(glyph-name . "clefs.nonexistent")))))
  (let ((g (grob 'Clef)))
    (t (ly:clef::print g) g))
  (t (try (lambda () (ly:clef::print 1))))

  ;; ---- clef modifiers ----
  (let ()
    (define (alignment glyph . props)
      (let ((clef (grob 'Clef `(glyph . ,glyph))) (modifier (apply grob 'ClefModifier props)))
        (ly:grob-set-parent! modifier 0 clef)
        (ly:clef-modifier::calc-parent-alignment modifier)))
    (for-each
     (lambda (glyph)
       (t glyph (alignment glyph) (alignment glyph '(direction . 1)) (alignment glyph '(direction . -1)) (alignment glyph '(direction . 0))))
     '("clefs.G" "clefs.F" "clefs.C" "clefs.percussion" "G" "clefs.clefs.F" "cleclefs.fs.G" "clefs.G_change" ""))
    (let ((alignments '((G . (1 . 2)) (F . centred) (C) (mensural.c . (3 . 4)) (G . (5 . 6)))))
      (t (alignment "clefs.G" `(clef-alignments . ,alignments)) (alignment "clefs.F" `(clef-alignments . ,alignments))
         (alignment "clefs.C" `(clef-alignments . ,alignments) '(direction . 1))
         (alignment "clefs.mensural.c" `(clef-alignments . ,alignments) '(direction . 1))
         (alignment "clefs.G" '(clef-alignments . ()) '(direction . 1))))
    (t (try (lambda () (ly:clef-modifier::calc-parent-alignment 'x)))))

  ;; ---- key signatures ----
  (let ()
    (define (key name alterations c0 . props)
      (let ((g (apply grob name `(alteration-alist . ,alterations) `(c0-position . ,c0)
                      `(alteration-glyph-name-alist . ,standard-alteration-glyph-name-alist) props)))
        (show (ly:key-signature-interface::print g))))
    (define flats '((6 . -1/2) (2 . -1/2) (5 . -1/2) (1 . -1/2) (4 . -1/2) (0 . -1/2) (3 . -1/2)))
    (define sharps '((3 . 1/2) (0 . 1/2) (4 . 1/2) (1 . 1/2) (5 . 1/2) (2 . 1/2) (6 . 1/2)))
    (define (first-n l n) (reverse (list-head l n)))
    (t (key 'KeySignature '() -6))
    (for-each
     (lambda (n)
       (t 'flats n (key 'KeySignature (first-n flats n) -6))
       (t 'sharps n (key 'KeySignature (first-n sharps n) -6))
       (t 'naturals n (key 'KeyCancellation (first-n flats n) -6))
       (t 'naturals n (key 'KeyCancellation (first-n sharps n) -6)))
     '(1 2 3 5 7))
    ;; other clefs
    (for-each
     (lambda (c0)
       (t 'c0 c0 (key 'KeySignature (first-n flats 4) c0) (key 'KeySignature (first-n sharps 4) c0)
          (key 'KeyCancellation (first-n sharps 4) c0)))
     '(6 0 -1 -2 -4 -13 1))
    ;; mixed alterations, alterations in an octave, padding
    (t (key 'KeySignature '((6 . -1/2) (3 . 1/2) (0 . 0) (4 . 1) (1 . -1)) -6))
    (t (key 'KeySignature '((0 . 0) (1 . 0) (4 . 0) (5 . 0)) -6))
    (t (key 'KeySignature '(((0 . 3) . 1/2) ((1 . 6) . -1/2) ((-1 . 0) . 0)) -6))
    (t (key 'KeySignature (first-n sharps 3) -6 '(padding . 0.25)) (key 'KeyCancellation (first-n flats 3) -6 '(padding . 0.25)))
    (t (key 'KeySignature (first-n sharps 3) -6 '(padding-pairs . ((("accidentals.sharp" . "accidentals.sharp") . 0.5))))
       (key 'KeyCancellation (first-n sharps 3) -6
            '(padding-pairs . ((("accidentals.natural" . "accidentals.natural") . 0.7) (("accidentals.natural" . #f) . 9)))))
    (t (key 'KeySignature (first-n flats 3) -6 '(flat-positions . ((-5 . 5)))) (key 'KeySignature (first-n sharps 2) -6 '(sharp-positions . (6 0 1 2 3 4 5))))
    (t (key 'KeySignature (first-n flats 2) -6 '(font-size . -3)))
    ;; alterations without glyph, glyphs the font lacks
    (ly:expect-warning "No glyph found for alteration: 7/8")
    (t (key 'KeySignature '((6 . -1/2) (2 . 7/8) (5 . -1/2)) -6))
    (ly:expect-warning "alteration not found")
    (ly:expect-warning "alteration not found")
    (t (key 'KeySignature '((6 . -1/2) (2 . 1/2) (5 . -1/2)) -6
            '(alteration-glyph-name-alist . ((-1/2 . "accidentals.nonexistent") (1/2 . "accidentals.sharp")))))
    (ly:expect-warning "No glyph found for alteration: 0")
    (t (key 'KeyCancellation '((6 . -1/2)) -6 '(alteration-glyph-name-alist . ((-1/2 . "accidentals.flat"))))))

  ;; ---- chord names ----
  (let ((g (grob 'ChordName)) (h (grob 'ChordName '(begin-of-line-visible . #f))))
    (t (ly:chord-name::after-line-breaking g) (ly:chord-name::after-line-breaking h) g h))

  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory clef-key-tests)
