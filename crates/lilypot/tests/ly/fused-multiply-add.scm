;;; Expressions that C compilers contract into one fused multiply-add on
;;; arm64 (Clang's default -ffp-contract=on): roofs of skyline buildings,
;;; Pango's matrix arithmetic behind transforms, linear_interpolate (used
;;; for the points of ellipses), the quantisation of ellipse skylines,
;;; the dot and cross products of offsets (rounded polygons).
;;; The numbers are not rounded: the expectations were recorded with
;;; LilyPond on arm64, and LilyPot fuses the same operations there.  On
;;; x86-64 neither program fuses, and the last digits differ from these.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; Deterministic pseudo-random numbers with many significant digits.
(define seed 12345)
(define (coordinate)
  (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648))
  (- (* 20.0 (/ seed 2147483648.0)) 10.0))
(define (generate n thunk)
  (if (= n 0) '() (let ((x (thunk))) (cons x (generate (- n 1) thunk)))))

;; ---- skylines -----------------------------------------------------------------

(define (sloped-segment)
  (let* ((x1 (coordinate)) (x2 (+ x1 0.1 (abs (coordinate)))))
    (list x1 (coordinate) x2 (coordinate))))

(define sky (ly:make-skyline (generate 30 sloped-segment) X UP))
;; Building::precompute (start - slope * x) and Building::height (slope * x + y).
(t (ly:skyline->points sky X))
(t (generate 30 (lambda () (ly:skyline-height sky (coordinate)))))
(t (ly:skyline-max-height sky) (ly:skyline-max-height-position sky))
;; Building::above while merging.
(t (ly:skyline->points (ly:skyline-merge sky (ly:make-skyline (generate 30 sloped-segment) X UP)) X))
(t (ly:skyline->points (ly:skyline-pad sky 0.37) X))
(define other (ly:make-skyline (generate 30 sloped-segment) X DOWN))
(t (ly:skyline-distance sky other) (ly:skyline-touching-point sky other) (ly:skyline-distance sky other 0.7))

;; ---- transforms ---------------------------------------------------------------

(define rotation (ly:make-rotation 37.3 (cons 1.7 -2.9)))
(t (ly:transform->list rotation))
(t (map (lambda (i) (rotation (cons (coordinate) (coordinate)))) (iota 10)))
(define composed (rotation (ly:make-transform 0.83 0.41 -0.27 1.13 0.37 -0.71)))
(t (ly:transform->list composed))
(t (ly:transform->list (composed (ly:make-translation (cons 2.3 -1.9)))))
(t (ly:transform->list ((ly:make-scaling 1.3 0.7) rotation)))

;; ---- ellipses -----------------------------------------------------------------

(define (points stencil axis)
  (let ((pair (ly:skylines-for-stencil stencil axis)))
    (list (ly:skyline->points (car pair) X) (ly:skyline->points (cdr pair) X))))
(t (points (make-ellipse-stencil 2.3 1.1 0.13 #f) X))
(t (points (make-partial-ellipse-stencil 1.7 0.9 17.0 211.0 0.11 #t #f) Y))
(t (points (ly:stencil-rotate (make-ellipse-stencil 1.3 0.7 0.1 #t) 23 0 0) X))
(t (points (ly:round-filled-box '(-1.3 . 2.1) '(-0.7 . 0.9) 1.1) X))
(t (points (ly:stencil-rotate (ly:round-filled-box '(-1.3 . 2.1) '(-0.7 . 0.9) 0.3) 31 0 0) Y))
;; ---- polygons -----------------------------------------------------------------

;; Lookup::round_polygon: the orientation from cross products, the
;; shrinking from dot products.
(define (polygon n) (generate n (lambda () (cons (coordinate) (coordinate)))))
(for-each (lambda (ext) (t (ly:stencil-expr (ly:round-polygon (polygon 5) 0.37 ext #t))))
          '(-1.0 -0.6 0.5))

;; ---- stencils -----------------------------------------------------------------

;; Stencil::rotate_degrees and align_to (the inlined, fused
;; Interval::linear_combination), add_at_edge and stack.
(define (span) (let ((a (coordinate))) (cons a (+ a 3 (abs (coordinate))))))
(define box (ly:round-filled-box (span) (span) 0.1))
(for-each (lambda (angle)
            (let ((s (ly:stencil-rotate box angle (coordinate) (coordinate))))
              (t (ly:stencil-extent s X) (ly:stencil-extent s Y))))
          '(13.7 -71.3 211.9))
(t (ly:stencil-extent (ly:stencil-aligned-to box X (coordinate)) X)
   (ly:stencil-extent (ly:stencil-aligned-to box Y 0.37) Y))
(t (ly:stencil-extent (ly:stencil-combine-at-edge box X LEFT box 0.37) X)
   (ly:stencil-extent (ly:stencil-stack box Y UP box 0.71) Y))
