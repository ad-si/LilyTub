;;; Skylines of stencils: ly:skylines-for-stencil for every kind of stencil
;;; expression, glyphs of the music fonts, text, and markup.  Only fonts
;;; shipped with LilyPond are used.
;;;
;;; Not here:
;;; - a named-glyph whose font is not a scaled music font: GNU LilyPond
;;;   dereferences a null pointer;
;;; - expressions with too few arguments, where GNU LilyPond reads them with
;;;   its unchecked car and cdr: it reads memory it should not, and crashes;
;;; - a stencil with an infinite extent whose expression does not tell the
;;;   outline: GNU LilyPond aborts on a failed assertion;
;;; - \note, which needs ly:note-head::stem-attachment; a note is put
;;;   together by hand instead;
;;; - \epsfile, which needs a parser to note the file; a stencil like the
;;;   one it makes is built by hand instead.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The key, message and arguments of an error; not the name of the
;; procedure, which GNU LilyPond derives from its C++ function names.
(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

;; ---- how skylines are shown ------------------------------------------------------

;; The points of both skylines, as they are.
(define (points stencil axis)
  (let ((pair (ly:skylines-for-stencil stencil axis)))
    (list (ly:skyline->points (car pair) axis) (ly:skyline->points (cdr pair) axis))))
(define (show= name stencil) (t name (points stencil X)) (t name (points stencil Y)))

;; Where roofs are sloped, the points depend on whether the compiler fuses
;; multiply-add (it does on arm64, not on x86-64) and, where buildings start
;; at the same place at the same height, on the order in which the C++
;; library sorts them.  This changes last digits, and it makes buildings of
;; zero width appear, disappear, or split a building in two.  For such
;; stencils the outline is shown instead: the points without the buildings
;; of zero width, with roofs that continue each other joined, to six
;; decimals.

;; Halfway cases are moved away from the numbers with few binary digits
;; that glyph coordinates are full of.  Adding 0.0 turns -0.0 into 0.0.
(define (round6 x) (if (or (inf? x) (nan? x)) x (+ 0.0 (/ (round (+ (* x 1e6) 0.3)) 1e6))))
(define (close? a b) (or (= a b) (< (abs (- a b)) 1e-9)))
(define (swap-points points) (map (lambda (p) (cons (cdr p) (car p))) points))
;; Buildings as (start start-height end end-height).
(define (buildings points)
  (if (null? points) '() (cons (list (caar points) (cdar points) (caadr points) (cdadr points)) (buildings (cddr points)))))
(define (slope b) (if (= (cadr b) (cadddr b)) 0.0 (/ (- (cadddr b) (cadr b)) (- (caddr b) (car b)))))
(define (zero-width? b) (close? (car b) (caddr b)))
(define (continues? a b)
  (and (close? (caddr a) (car b)) (close? (cadddr a) (cadr b)) (<= (abs (- (slope a) (slope b))) (* 1e-7 (+ 1 (abs (slope a)))))))
(define (join bs)
  (cond ((or (null? bs) (null? (cdr bs))) bs)
        ((continues? (car bs) (cadr bs)) (join (cons (list (car (car bs)) (cadr (car bs)) (caddr (cadr bs)) (cadddr (cadr bs))) (cddr bs))))
        (else (cons (car bs) (join (cdr bs))))))
(define (corners bs)
  (let loop ((bs bs) (last #f) (out '()))
    (if (null? bs)
        (reverse out)
        (let* ((b (car bs))
               (out (if (and last (close? (car b) (car last)) (close? (cadr b) (cdr last))) out (cons (cons (car b) (cadr b)) out)))
               (end (cons (caddr b) (cadddr b))))
          (loop (cdr bs) end (cons end out))))))
(define (remove-if pred l)
  (cond ((null? l) '()) ((pred (car l)) (remove-if pred (cdr l))) (else (cons (car l) (remove-if pred (cdr l))))))
(define (outline skyline axis)
  (let* ((points (ly:skyline->points skyline axis))
         (c (map (lambda (p) (cons (round6 (car p)) (round6 (cdr p))))
                 (corners (join (remove-if zero-width? (buildings (if (= axis X) points (swap-points points)))))))))
    (if (= axis X) c (swap-points c))))
(define (outlines stencil axis)
  (let ((pair (ly:skylines-for-stencil stencil axis)))
    (list (outline (car pair) axis) (outline (cdr pair) axis))))
(define (show name stencil) (t name (outlines stencil X)) (t name (outlines stencil Y)))

;; A stencil for an expression; the extents only matter where the
;; expression does not tell the outline.
(define (st expr) (ly:make-stencil expr '(-1 . 2) '(-3 . 4)))

;; ---- the procedure -------------------------------------------------------------

(define box (ly:round-filled-box '(0 . 2) '(-1 . 1) 0.1))
(define line (st '(draw-line 0.1 0 0 3 4)))
(t (ly:skylines-for-stencil box X) (ly:skyline-pair? (ly:skylines-for-stencil box Y)) (map ly:skyline-empty? (list (car (ly:skylines-for-stencil box X)) (cdr (ly:skylines-for-stencil box X)))))
(t (try (lambda () (ly:skylines-for-stencil 1 X))) (try (lambda () (ly:skylines-for-stencil box 2))) (try (lambda () (ly:skylines-for-stencil box 'x))) (try (lambda () (ly:skylines-for-stencil #f X))))
(t (try (lambda () (ly:skylines-for-stencil box))) (try (lambda () (ly:skylines-for-stencil box X Y))))

;; ---- empty stencils, and expressions that do not tell the outline ----------------

(show= 'empty (ly:make-stencil '()))
(show= 'empty-stencil empty-stencil)
(show= 'point-stencil point-stencil)
(show= 'spacer (ly:make-stencil '() '(0 . 2) '(1 . 3)))
(show= 'empty-string (ly:make-stencil "" '(0 . 2) '(1 . 3)))
(show= 'half-empty (ly:make-stencil '() '(0 . 2)))
;; The extents stand in.
(define eps-file (ly:make-stencil '(eps-file "x.eps" "%!PS-Adobe-3.0 EPSF-3.0" (10 20 70 50) 0.125) '(0 . 7.5) '(0 . 3.75)))
(show= 'eps-file eps-file)
(show 'eps-file-rotated (ly:stencil-rotate eps-file 30 0 0))
(show= 'eps-file-scaled (ly:stencil-scale eps-file 2 -1))
(show= 'embedded-ps (ly:make-stencil '(embedded-ps "0 0 moveto") '(0 . 2) '(1 . 3)))
(show= 'embedded-ps-no-height (ly:make-stencil '(embedded-ps "0 0 moveto") '(0 . 2)))
(show= 'embedded-ps-reversed (ly:make-stencil '(embedded-ps "0 0 moveto") '(2 . 0) '(3 . 1)))
(show= 'delayed (ly:make-stencil (list 'delay-stencil-evaluation (delay '(draw-line 0.1 0 0 3 4))) '(0 . 2) '(1 . 3)))
(show= 'url-link (ly:make-stencil '(url-link "https://lilypond.org" (0 . 2) (1 . 3)) '(0 . 2) '(1 . 3)))
(show= 'png-file (ly:make-stencil '(png-file "x.png" 10 10 1.0 #f) '(0 . 2) '(1 . 3)))
(show= 'embedded-svg (ly:make-stencil '(embedded-svg "<g/>") '(0 . 2) '(1 . 3)))
(show= 'footnote (ly:make-stencil '(footnote (draw-line 0 0 0 3 4)) '(0 . 2) '(1 . 3)))
(show= 'rotated-ps (ly:stencil-rotate (ly:make-stencil '(embedded-ps "0 0 moveto") '(0 . 2) '(1 . 3)) 90 0 0))
(show= 'translated-ps (ly:stencil-translate (ly:make-stencil '(embedded-ps "0 0 moveto") '(0 . 2) '(1 . 3)) '(1 . 1)))
;; Not when another part of the stencil does.
(show= 'ps-and-box (ly:stencil-add (ly:make-stencil '(embedded-ps "0 0 moveto") '(5 . 6) '(5 . 6)) box))

;; ---- lines ----------------------------------------------------------------------

(show= 'line-thin (st '(draw-line 0 0 0 3 4)))
(show= 'line-thin-level (st '(draw-line 0 1 2 4 2)))
(show= 'line-thin-upright (st '(draw-line 0 1 2 1 5)))
(show= 'line-point (st '(draw-line 1/2 1 1 1 1)))
(show 'line (st '(draw-line 0.1 0 0 3 4)))
(show 'line-backwards (st '(draw-line 0.3 3 4 -1 1)))
(show 'line-upright (st '(draw-line 0.2 1 1 1 3)))
(show 'line-level (st '(draw-line 0.2 1 1 3 1)))
(show 'line-exact (st '(draw-line 1/4 -1/2 3/2 2 -1)))
(show 'dashed-line (st '(dashed-line 0.1 0.5 0.3 3 2 0)))
(show 'dashed-line-back (st '(dashed-line 0.2 0.5 0.3 -3 -1 0.25)))
(show= 'dashed-line-thin (st '(dashed-line 0 0.5 0.3 4 0 0)))
;; Anything that is not a real number counts as zero.
(show= 'line-symbols (st '(draw-line x y 0 3 "4")))

;; ---- boxes ----------------------------------------------------------------------

(show= 'box (st '(round-filled-box 1 2 3 4 0)))
(show= 'box-small-blot (st '(round-filled-box 1 2 3 4 0.3)))
(show= 'box-blot-limit (st '(round-filled-box 1 2 3 4 0.5)))
(show 'box-blot (st '(round-filled-box 1 2 3 4 0.6)))
(show 'box-round (st '(round-filled-box 1 2 3 4 2)))
(show 'box-all-round (st '(round-filled-box 1 1 1 1 2)))
(show 'box-reversed (st '(round-filled-box -1 2 -3 4 1.2)))
(show= 'box-empty (st '(round-filled-box 1 -2 3 4 1.2)))
(show= 'box-empty-y (st '(round-filled-box 1 2 3 -4 0)))
(show= 'box-flat (st '(round-filled-box 1 2 0 0 0)))
(show= 'ly:round-filled-box box)
(show= 'frame (st '(combine-stencil (round-filled-box 0 0.1 0 2 0) (round-filled-box -1.9 2 0 2 0) (round-filled-box 0 2 0 0.1 0) (round-filled-box 0 2 -1.9 2 0))))

;; ---- circles and ellipses -------------------------------------------------------

(show 'circle (st '(circle 1 0 #t)))
(show 'circle-thick (st '(circle 1.5 0.2 #f)))
(show= 'circle-tiny (st '(circle 0.01 0 #t)))
(show= 'circle-zero (st '(circle 0 0 #t)))
(show 'circle-zero-thick (st '(circle 0 0.5 #t)))
(show 'ellipse (st '(ellipse 2 1 0.1 #f)))
(show 'ellipse-thin (st '(ellipse 0.5 3 0 #t)))
(show 'partial-ellipse (st '(partial-ellipse 2 1 0 90 0.1 #f #f)))
(show 'partial-ellipse-connected (st '(partial-ellipse 2 1 30 200 0.1 #t #f)))
(show 'partial-ellipse-filled (st '(partial-ellipse 1 2 -45 45 0 #f #t)))
(show 'partial-ellipse-full (st '(partial-ellipse 1 2 10 10 0.2 #f #f)))
(show 'partial-ellipse-backwards (st '(partial-ellipse 1.5 1.5 300 -500 0.1 #f #f)))

;; ---- polygons -------------------------------------------------------------------

(show= 'triangle (st '(polygon (0 0 3 1 1 4) 0 #t)))
(show 'rectangle (st '(polygon (0 0 2 0 2 1 0 1) 0.1 #t)))
(show 'pentagon (st '(polygon (0 0 3 1 1 4 -2 2 1 1) 0.4 #f)))
(show 'polygon-closed (st '(polygon (0 0 3 1 1 4 0 0) 0.2 #f)))
(show= 'polygon-two-points (st '(polygon (0 0 3 1) 0 #t)))
(show= 'polygon-one-point (st '(polygon (1 2) 0.5 #t)))
(show= 'polygon-no-points (st '(polygon () 0.5 #t)))
;; The coordinates are the first list of numbers found.
(show= 'polygon-nested (st '(polygon ((x) ((0 0 3 1 1 4) 5 6)) 0 #t)))
(show 'ly:round-polygon (ly:round-polygon '((0 . 0) (2 . 0) (1 . 2)) 0.2 1.0 #f))
(t (try (lambda () (points (st '(polygon (0 0 3 1 1) 0 #t)) X))))

;; ---- paths ----------------------------------------------------------------------

(show 'path (st '(path 0.1 (moveto 0 0 lineto 2 1 rlineto 1 -2 curveto 3 3 5 5 6 6 rcurveto -1 -1 -1 -1 -1 -1 closepath))))
(show 'path-relative (st '(path 0.2 (rmoveto 1 1 rlineto 1 0 rmoveto 1 1 rlineto 0 1 moveto 0 0 rcurveto 0 1 1 1 1 0 closepath closepath) round round #t)))
(show 'path-thin (st '(path 0 (moveto 0 0 curveto 0 2 3 2 3 0 lineto 1.5 -1 closepath) butt miter #f)))
(show 'path-curve (st '(path 0.1 (moveto 0 0 curveto 1 2 3 2 4 0))))
(show 'path-loop (st '(path 0.05 (moveto 0 0 curveto 4 3 -2 3 2 0))))
(show 'path-short-curve (st '(path 0 (moveto 0 0 curveto 0.02 0.05 0.05 0.05 0.1 0))))
(show 'path-straight-curve (st '(path 0.1 (moveto 0 0 curveto 1 1 2 2 3 3))))
(show= 'path-lines (st '(path 0 (moveto 0 0 lineto 2 0 lineto 2 3 lineto 0 3 closepath))))
(show= 'path-only-moves (st '(path 0.1 (moveto 0 0 rmoveto 1 1 closepath))))
(show= 'path-empty (st '(path 0.1 ())))
;; The commands are the first list found that starts with one.
(show= 'path-nested (st '(path 0 (1 2 (x (lineto 1 2 lineto 4 2))) (moveto 5 5 lineto 6 6))))
(show= 'path-no-commands (st '(path 0.1 (1 2 3) round)))
(show 'make-path-stencil (make-path-stencil '(moveto 0 0 lineto 1 2 curveto 2 2 3 1 3 0 closepath) 0.1 1 1 #t))
(show 'make-path-stencil-scaled (make-path-stencil '(M 0 0 L 1 2 c 1 0 2 -1 2 -2 z) 0.1 2 -0.5 #f))
(ly:expect-warning "Malformed path for path stencil.")
(ly:expect-warning "Malformed path for path stencil.")
(show 'path-malformed (st '(path 0.1 (moveto 0 0 lineto 1 1 lineto 2 0 bogus 1 2 lineto 3 3))))
(ly:expect-warning "Malformed path for path stencil.")
(t (points (st '(path 0 (lineto 1 0 5 5))) X))
(t (try (lambda () (points (st '(path 0 (moveto 0 0 lineto 1))) X))) (try (lambda () (points (st '(path 0 (rmoveto 1))) X))) (try (lambda () (points (st '(path 0 (rcurveto))) X))))

;; ---- translated, rotated, scaled and combined stencils ---------------------------

(show= 'translated (ly:stencil-translate box '(1 . 2)))
(show= 'translated-twice (ly:stencil-translate-axis (ly:stencil-translate box '(1 . 2)) -3 X))
(show= 'rotated-90 (ly:stencil-rotate box 90 0 0))
(show= 'rotated-180 (ly:stencil-rotate-absolute box 180 1 1))
(show 'rotated-45 (ly:stencil-rotate box 45 -1 -1))
(show 'rotated-line (ly:stencil-rotate-absolute line 30 1 2))
(show 'rotated-round-box (ly:stencil-rotate (st '(round-filled-box 1 2 3 4 0.6)) 20 0 0))
(show 'rotated-small-blot (ly:stencil-rotate (st '(round-filled-box 1 2 3 4 0.3)) -10 1 1))
(show= 'scaled (ly:stencil-scale box 2 3))
(show= 'flipped (ly:stencil-scale box -1 -2))
(show= 'scaled-to-nothing (ly:stencil-scale box 0 1))
(show 'scaled-line (ly:stencil-scale line -2 1))
(show 'scaled-blot (ly:stencil-scale (st '(round-filled-box 1 2 3 4 0.3)) 2 1))
(show 'scaled-circle (ly:stencil-scale (st '(circle 1 0.1 #f)) 3 0.5))
(show 'scaled-ellipse (ly:stencil-scale (st '(partial-ellipse 2 1 30 200 0.1 #t #f)) 2 0.5))
(show 'scaled-curve (ly:stencil-scale (st '(path 0.1 (moveto 0 0 curveto 1 2 3 2 4 0))) 0.3 3))
(show 'combined (ly:stencil-add box line (ly:stencil-translate (st '(circle 1 0.1 #f)) '(3 . 0))))
(show 'nested (ly:stencil-scale (ly:stencil-rotate (ly:stencil-translate (st '(circle 1 0.1 #f)) '(3 . 0)) 30 0 0) 1.5 0.5))
(show 'at-edge (ly:stencil-combine-at-edge box X RIGHT line 0.5))
(show 'stacked (ly:stencil-stack box Y UP (ly:stencil-rotate box 30 0 0) 0.2 3))
(show= 'aligned (ly:stencil-aligned-to box X CENTER))
(show= 'bracket (ly:bracket Y '(0 . 4) 0.2 0.5))
;; Arguments of the wrong type count as nothing.
(show= 'translate-by-symbol (st '(translate-stencil x (round-filled-box 1 2 3 4 0))))
(show= 'translate-by-symbols (st '(translate-stencil (1 . y) (round-filled-box 1 2 3 4 0))))
(show= 'rotate-about-symbol (st '(rotate-stencil (90 x) (round-filled-box 1 2 3 4 0))))
(t (try (lambda () (points (st '(translate-stencil (1 . 2))) X))) (try (lambda () (points (st '(translate-stencil)) X))) (try (lambda () (points (st '(scale-stencil (2) (draw-line 0 0 0 1 1))) X))))
(t (try (lambda () (points (st '(scale-stencil 2 (draw-line 0 0 0 1 1))) X))) (try (lambda () (points (st '(rotate-stencil (90) (draw-line 0 0 0 1 1))) X))) (try (lambda () (points (st '(rotate-stencil (90 (0 . 0)))) X))))
;; Nothing comes of an improper list of stencils.
(show= 'combine-improper (st '(combine-stencil . 5)))

;; ---- expressions around other expressions ----------------------------------------

;; The outline of the stencil given as outline, not of the drawing.
(show 'with-outline (ly:stencil-outline line box))
(show 'with-outline-line (ly:stencil-outline box line))
(show= 'with-outline-empty (ly:stencil-outline line empty-stencil))
(show 'color (st '(color (1 0 0 1) (draw-line 0.1 0 0 3 4))))
(show 'stencil-with-color (stencil-with-color line '(0.5 0.5 0.5)))
(show 'grob-cause (st '(grob-cause #f (draw-line 0.1 0 0 3 4))))
(show 'output-attributes (st '(output-attributes ((id . "x")) (draw-line 0.1 0 0 3 4))))
(show= 'utf-8-string (st '(utf-8-string "C059 10" "text" (round-filled-box 1 2 3 4 0))))
(t (try (lambda () (points (st '(with-outline)) X))) (try (lambda () (points (st '(color (1 0 0 1))) X))) (try (lambda () (points (st '(grob-cause)) X))) (try (lambda () (points (st '(utf-8-string "C059 10")) X))))

;; ---- music glyphs -----------------------------------------------------------------

;; A paper like the default one, at a staff size of 20 points.
(define paper (ly:make-output-def))
(define pscope (ly:output-def-scope paper))
(define pt (/ 25.4 72.27))
(module-define! pscope 'mm 1.0)
(module-define! pscope 'in 25.4)
(module-define! pscope 'pt pt)
(layout-set-absolute-staff-size-in-module pscope (* 20 pt))
(define fonts '((music . "emmentaler") (serif . "LilyPond Serif") (sans . "LilyPond Sans Serif") (typewriter . "LilyPond Monospace")))
(define defaults
  `((fonts . ,fonts) (baseline-skip . 3) (word-space . 0.6) (replacement-alist . ()) (string-transformers . (,ly:perform-text-replacements))))
(module-define! pscope 'property-defaults defaults)
(define base-props `((font-encoding . latin1) (font-size . 0) ,@defaults))
(define (props . more) (list more base-props))
(define (music-font . more) (ly:paper-get-font paper (list more `((fonts . ,fonts) (font-encoding . fetaMusic)))))
(define m0 (music-font))
(define (glyph font name) (ly:font-get-glyph font name))

(for-each (lambda (name) (show name (glyph m0 name)))
          '("noteheads.s0" "noteheads.s1" "noteheads.s2" "noteheads.sM1" "noteheads.s2cross" "noteheads.s0harmonic" "noteheads.s2slash" "noteheads.d1triangle"
            "clefs.G" "clefs.F" "clefs.C" "clefs.G_change" "clefs.F_change" "clefs.percussion" "clefs.tab"
            "rests.0" "rests.1" "rests.2" "rests.3" "rests.4" "rests.5" "rests.M1" "rests.0o"
            "accidentals.sharp" "accidentals.flat" "accidentals.natural" "accidentals.doublesharp" "accidentals.flatflat" "accidentals.leftparen"
            "flags.u3" "flags.u4" "flags.u5" "flags.d3" "flags.d4" "flags.d6" "flags.ugrace"
            "scripts.ufermata" "scripts.trill" "scripts.staccato" "scripts.sforzato" "scripts.segno" "scripts.coda" "scripts.turn" "scripts.upbow"
            "timesig.C44" "timesig.C22" "dots.dot" "pedal.Ped" "pedal.*" "arrowheads.open.01" "brackettips.up" "ties.lyric.default"
            "f" "p" "m" "s" "z" "zero" "five" "plus" "comma"))
;; A glyph without outline, which is no glyph without outline in the font.
(show= "space" (glyph m0 "space"))
(show= 'unknown-glyph (glyph m0 "nonexistent"))
(show= 'unknown-glyph-by-hand (ly:make-stencil (list 'named-glyph m0 "nonexistent") '(0 . 1) '(0 . 2)))
(show= 'space-by-hand (ly:make-stencil (list 'named-glyph m0 "space") '(0 . 1) '(0 . 2)))
;; The other design sizes, magnified.
(for-each (lambda (size)
            (let ((font (music-font `(font-size . ,size))))
              (t size (ly:font-name font) (ly:font-magnification font))
              (show size (glyph font "clefs.G"))
              (show size (glyph font "noteheads.s2"))
              (show size (glyph font "flags.u3"))))
          '(-6 -4 -3 -2 -1 1 2 3 6 10 0.5))
(define braces (music-font '(font-encoding . fetaBraces)))
(show 'brace (glyph braces "brace100"))
(show 'brace-small (glyph braces "brace0"))
(show 'brace-large (glyph (music-font '(font-encoding . fetaBraces) '(font-size . 2)) "brace300"))
(show 'clef-translated (ly:stencil-translate (glyph m0 "clefs.G") '(1.5 . -0.5)))
(show 'clef-rotated (ly:stencil-rotate (glyph m0 "clefs.G") 30 0 0))
(show 'clef-upside-down (ly:stencil-rotate (glyph m0 "clefs.G") 180 0 0))
(show 'clef-scaled (ly:stencil-scale (glyph m0 "clefs.G") 0.5 2))
(show 'clef-mirrored (ly:stencil-scale (glyph m0 "clefs.G") -1 1))
(show 'clef-large (ly:stencil-scale (glyph m0 "clefs.G") 10 10))
(show 'head-tiny (ly:stencil-scale (glyph m0 "noteheads.s2") 0.05 0.05))
;; A note with stem and flag.
(define note
  (ly:stencil-add (glyph m0 "noteheads.s2")
                  (ly:stencil-translate (ly:round-filled-box '(-0.065 . 0.065) '(0 . 3.5) 0.04) '(1.25 . 0.2))
                  (ly:stencil-translate (glyph m0 "flags.u3") '(1.25 . 3.5))))
(show 'note note)
(show 'note-rotated (ly:stencil-rotate note -90 0 0))

;; ---- text -------------------------------------------------------------------------

(define (text m . more) (interpret-markup paper (apply props more) m))
(show 'text (text "Hello"))
(show= 'text-empty (text ""))
(show= 'text-space (text " "))
(show 'text-spaces (text "A  b"))
(show 'text-bold (text "Hello" '(font-series . bold)))
(show 'text-italic (text "Hello" '(font-shape . italic)))
(show 'text-bold-italic (text "Hello" '(font-series . bold) '(font-shape . italic)))
(show 'text-sans (text "Hello" '(font-family . sans)))
(show 'text-typewriter (text "Hello" '(font-family . typewriter)))
(show 'text-sans-bold-italic (text "Hxg" '(font-family . sans) '(font-series . bold) '(font-shape . italic)))
(for-each (lambda (size) (show size (text "Hxg" `(font-size . ,size)))) '(-6 -3 -2.5 -1 1 2 3 6 12))
;; Kerning and ligatures.
(show 'kerning (text "AV Tor Ty. ffi fl office"))
(show 'no-ligatures (text "office affluent" '(font-features . ("-liga"))))
(show 'no-kerning (text "AVA Ty" '(font-features . ("-kern"))))
(show 'fractions (text "1/2 fi" '(font-name . "TeX Gyre Schola") '(font-features . ("frac" "smcp"))))
;; Other scripts, accents, and marks placed by the font.
(show 'cyrillic (text "Привет, мир!"))
(show 'greek (text "αβγ δ Ω"))
(show 'accents (text "naïve café Åse Ærø ß"))
(show 'punctuation (text "a©b (c) [x] «y» — “q” 3×4 ¼"))
(show 'marks (text "é é x́ ạ̈" '(font-name . "TeX Gyre Schola")))
;; Small capitals: capitals of a smaller size in C059, a font feature in TeX Gyre Schola.
(show 'small-caps (text "Hello World" '(font-variant . small-caps)))
(show 'small-caps-feature (text "Hello World" '(font-variant . small-caps) '(font-name . "TeX Gyre Schola")))
;; A character missing in the first family comes from the next, but its
;; outline is looked up in the first.
(show 'fallback (text "Việt ễ" '(font-name . "C059, TeX Gyre Schola")))
;; Text in the music font.
(show 'dynamics (text "fmprsz" '(font-encoding . fetaText)))
(show 'numbers (text "ff mp sfz 0123456789 +-.," '(font-encoding . fetaText)))
(for-each (lambda (size) (show size (text "f12" '(font-encoding . fetaText) `(font-size . ,size)))) '(-6 -3 -1 1 2 3 4 6))
;; An upright face standing in for an italic one is sheared.
(show 'synthetic-italic (text "f 12" '(font-name . "Emmentaler-20 Italic")))
(show 'synthetic-oblique (text "sfz" '(font-name . "Emmentaler-20 Oblique") '(font-size . 3)))
(for-each (lambda (name) (show name (text "Hey, Wäg!" `(font-name . ,name))))
          '("C059" "C059 Bold" "C059 Italic 12" "C059, Bold Italic" "TeX Gyre Schola" "TeX Gyre Schola Bold 12" "TeX Gyre Schola Italic" "TeX Gyre Heros"
            "TeX Gyre Heros, Italic" "TeX Gyre Heros Bold" "TeX Gyre Cursor" "TeX Gyre Cursor Bold Italic" "Nimbus Sans" "Nimbus Sans Bold Italic" "Nimbus Mono PS"
            "Nimbus Mono PS Bold Italic 5"))
(show 'text-rotated (ly:stencil-rotate (text "Hey") 30 0 0))
(show 'text-scaled (ly:stencil-scale (text "Hey") 2 0.5))
(show 'text-mirrored (ly:stencil-scale (text "Hey") -1 1))
;; The expression of a text by hand: glyphs the font does not have are
;; represented by their boxes.
(define hey (ly:stencil-expr (text "Hey")))
(define glyph-string (caddr (cadddr hey)))
(define (with-glyphs proc)
  (ly:make-stencil (append (list-head glyph-string 5) (list (proc (list-ref glyph-string 5))) (list-tail glyph-string 6)) '(0 . 1) '(0 . 1)))
(define (with-index glyphs index)
  (cons (append (list-head (car glyphs) 4) (list index) (list-tail (car glyphs) 5)) (cdr glyphs)))
(show 'glyph-string (ly:make-stencil glyph-string '(0 . 1) '(0 . 1)))
(show 'glyph-string-no-such-glyph (with-glyphs (lambda (glyphs) (with-index glyphs 99999))))
(show 'glyph-string-negative-index (with-glyphs (lambda (glyphs) (with-index glyphs -1))))
(show 'glyph-string-odd-index (with-glyphs (lambda (glyphs) (with-index glyphs 'x))))
(show= 'glyph-string-no-glyphs (with-glyphs (lambda (glyphs) '())))
(show 'glyph-string-odd-height (with-glyphs (lambda (glyphs) (cons (list 1.0 'x 0.25 0.5 (list-ref (car glyphs) 4)) (cdr glyphs)))))
(t (try (lambda () (points (ly:make-stencil (cons* 'glyph-string 1 (cddr glyph-string)) '(0 . 1) '(0 . 1)) X)))
   (try (lambda () (points (ly:make-stencil (cons* 'glyph-string m0 (cddr glyph-string)) '(0 . 1) '(0 . 1)) X))))

;; ---- markup -----------------------------------------------------------------------

(show 'musicglyph (text (markup #:musicglyph "clefs.G" #:musicglyph "noteheads.s2")))
(show 'draw-circle (text (markup #:draw-circle 1 0.1 #f)))
(show 'draw-circle-filled (text (markup #:draw-circle 0.7 0 #t)))
(show 'rotate (text (markup #:rotate 30 "Hello")))
(show 'rotate-glyph (text (markup #:rotate -45 #:musicglyph "clefs.F")))
(show 'scale (text (markup #:scale '(2 . 0.5) "Hello")))
(show 'scale-mirror (text (markup #:scale '(-1 . 1) #:musicglyph "clefs.G")))
(show= 'box (text (markup #:box "box")))
(show 'fraction (text (markup #:fraction "1" "2")))
(show= 'postscript (text (markup #:postscript "0 0 moveto 1 1 lineto stroke")))
(show= 'postscript-in-line (text (markup #:with-dimensions '(0 . 2) '(0 . 1) #:postscript "0 0 moveto 1 1 lineto stroke")))
(show 'path (text (markup #:path 0.1 '((moveto 0 0) (lineto 1 2) (curveto 2 2 3 1 3 0) (closepath)))))
(show 'path-filled (text (markup #:override '(filled . #t) #:path 0.2 '((moveto 0 0) (rlineto 1 2) (rcurveto 1 0 2 -1 2 -2) (closepath)))))
(show= 'filled-box (text (markup #:filled-box '(0 . 2) '(-1 . 1) 0.3)))
(show 'filled-box-round (text (markup #:filled-box '(0 . 2) '(-1 . 1) 0.8)))
(show 'with-color (text (markup #:with-color "red" "red")))
(show 'with-color-glyph (text (markup #:with-color '(0 0.5 1) #:musicglyph "rests.2")))
(show 'with-url (text (markup #:with-url "https://lilypond.org" "link")))
(show 'transparent (text (markup #:transparent "gone")))
(show 'whiteout (text (markup #:whiteout "white")))
(show 'whiteout-outline (text (markup #:override '(style . outline) #:whiteout "white")))
(show 'underline (text (markup #:underline "under" #:super "x" #:sub "y" #:huge "A" #:tiny "B")))
(show 'columns (text (markup #:column ("ab" #:bold "cd") #:center-column ("Hello" "W"))))
(show 'draw-line (text (markup #:draw-line '(3 . 2) #:draw-dashed-line '(3 . 2) #:draw-dotted-line '(3 . 2))))
(show 'triangle (text (markup #:triangle #t #:triangle #f)))
(show 'frames (text (markup #:circle "c" #:ellipse "e" #:oval "o" #:rounded-box "r" #:bracket "b" #:parenthesize "p")))
(show 'dynamic (text (markup #:dynamic "sfz" #:number "12" #:finger "3")))
(show 'beam (text (markup #:beam 3 0.5 0.3 #:arrow-head X RIGHT #t #:arrow-head Y UP #f)))
(show 'rest (text (markup #:rest (ly:make-duration 2 0) #:rest (ly:make-duration 0 0) #:tied-lyric "a~b" #:fermata)))
(show= 'spaces (text (markup #:hspace 2 #:vspace 1 #:null #:strut)))
(show 'moved (text (markup #:translate '(1 . 2) "t" #:raise 1 "r" #:lower 1 "l" #:pad-around 0.5 "p" #:with-dimensions '(0 . 1) '(0 . 1) "d")))
(show= 'with-outline (text (markup #:with-outline (markup #:filled-box '(0 . 2) '(-1 . 1) 0) "outlined")))
(show 'with-dimension (text (markup #:with-dimension X '(0 . 1) "x")))
;; Markup commands that use the skylines.
(define (extents stencil) (list (ly:stencil-extent stencil X) (ly:stencil-extent stencil Y)))
(t (map round6 (list (car (stencil-true-extent (text "x") X)) (cdr (stencil-true-extent (text "x") X)) (car (stencil-true-extent (text "x") Y)) (cdr (stencil-true-extent (text "x") Y)))))
(t (map (lambda (iv) (cons (round6 (car iv)) (round6 (cdr iv)))) (extents (text (markup #:with-true-dimensions "fgj")))))
(t (map (lambda (iv) (cons (round6 (car iv)) (round6 (cdr iv)))) (extents (text (markup #:with-true-dimension Y #:italic "f")))))
(show 'with-true-dimensions (text (markup #:with-true-dimensions #:musicglyph "clefs.G")))

(ly:check-expected-warnings)
