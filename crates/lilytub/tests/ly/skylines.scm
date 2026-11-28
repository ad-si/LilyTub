;;; Skylines.
;;;
;;; Not here, because GNU LilyPond aborts on a failed assertion: the height
;;; of a skyline at an infinite position, the distance between skylines of
;;; the same direction, segments with a NaN or with one infinite height.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; Inexact numbers rounded to six decimals: the last digits depend on
;; whether the compiler fuses multiply-add (it does on arm64, not on x86-64).
;; Only used where roofs have slopes that are not powers of two.  Adding
;; 0.0 turns -0.0, which a tiny negative number rounds to, into 0.0.
(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (+ 0.0 (/ (round (* x 1e6)) 1e6)))
        (else x)))

;; The key, message and arguments of an error; not the name of the
;; procedure, which GNU LilyPond derives from its C++ function names.
(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

(define (up . segments) (ly:make-skyline segments X UP))
(define (down . segments) (ly:make-skyline segments X DOWN))

;; Everything there is to know about a skyline.
(define (show s)
  (list (ly:skyline->points s X) (ly:skyline-empty? s) (ly:skyline-max-height s) (ly:skyline-max-height-position s)))
(define (heights s . xs) (map (lambda (x) (ly:skyline-height s x)) xs))
(define (between a b . padding)
  (list (apply ly:skyline-distance a b padding) (apply ly:skyline-touching-point a b padding)))

;; ---- predicates ---------------------------------------------------------------

(define box (up '(0 1 2 1)))
(t box (ly:skyline? box) (ly:skyline? 1) (ly:skyline? '()) (ly:skyline? (cons box box)) (equal? box box) (equal? box (up '(0 1 2 1))))
(t (ly:skyline-pair? (cons (down) (up))) (ly:skyline-pair? (cons (up) (up))) (ly:skyline-pair? (cons (up) 1)) (ly:skyline-pair? box) (ly:skyline-pair? (list (down) (up))))

;; ---- empty skylines -----------------------------------------------------------

(t (show (up)) (show (down)) (show (ly:make-skyline '() Y UP)) (show (ly:make-skyline '() X CENTER)))
(t (ly:skyline->points (up) Y) (heights (up) 0 -1e300 1e300) (heights (down) 0))
;; Segments of zero width are dropped.
(t (show (up '(1 2 1 3))) (show (up '(1 2 1 2) '(3 0 3 0))) (ly:skyline-empty? (up '(0 0 0 0))))
(t (between (up) (down)) (between (down) (up)) (between (up) (down) 1) (between (up) (down '(0 1 2 1))) (between (up '(0 1 2 1)) (down) 2))
(t (show (ly:skyline-pad (up) 1)) (show (ly:skyline-pad (down) 0)) (show (ly:skyline-merge (up) (up))) (show (ly:skyline-merge (down) (down '(0 1 2 1)))) (show (ly:skyline-merge (up '(0 1 2 1)) (up))))

;; ---- single buildings ----------------------------------------------------------

(t (show box) (show (down '(0 1 2 1))) (show (up '(2 1 0 1))) (show (up '(0 -1 2 -1))) (show (down '(0 -1 2 -1))))
(t (heights box -1 0 1 2 3 1/2 0.0 -0.0 1e-300) (heights (down '(0 1 2 1)) -1 0 1 2 3))
(t (show (ly:make-skyline '((0 1 2 1)) Y UP)) (show (ly:make-skyline '((0 1 2 1)) Y DOWN)) (ly:skyline->points box Y) (ly:skyline->points (down '(0 1 2 1)) Y))
;; A skyline without a direction: every height is multiplied by zero.
(t (show (ly:make-skyline '((0 1 2 1)) X CENTER)) (show (ly:make-skyline '((0 1 2 3)) Y CENTER)))
;; Exact and inexact coordinates.
(t (show (up '(1/2 3/4 5/2 3/4))) (show (up '(0.5 0.75 2.5 0.75))) (show (up '(-1/3 1/7 2/3 1/7))))
;; Sloped roofs, in either order of the end points.
(t (show (up '(0 0 4 2))) (show (up '(4 2 0 0))) (show (down '(0 0 4 2))) (show (up '(0 2 4 0))) (show (up '(-2 -1 2 1))))
(t (heights (up '(0 0 4 2)) -1 0 1 2 3 4 5) (heights (down '(0 0 4 2)) 0 1 4) (heights (up '(1 3 5 1)) 1 2 3 5))
;; Too steep a roof becomes flat, at its higher end.
(t (show (up '(0 0 0.0000001 1))) (show (up '(0 0 0.000001 1))) (show (up '(0 0 0.000002 1))) (show (down '(0 5 0.0000001 -5))))

;; ---- infinite bounds -----------------------------------------------------------

(t (show (up '(-inf.0 1 +inf.0 1))) (show (up '(0 1 +inf.0 1))) (show (up '(-inf.0 2 0 2))) (show (down '(-inf.0 1 +inf.0 1))) (show (up '(+inf.0 1 -inf.0 1))))
(t (heights (up '(0 1 +inf.0 1)) -1 0 1e300) (heights (up '(-inf.0 2 0 2)) -1e300 0 1))
(t (show (up '(0 +inf.0 1 +inf.0))) (show (up '(0 -inf.0 1 -inf.0))) (show (down '(0 +inf.0 1 +inf.0))) (show (down '(0 -inf.0 1 -inf.0))))
(t (show (up '(-inf.0 1 +inf.0 1) '(0 3 1 3))) (show (up '(-inf.0 1 0 1) '(0 2 +inf.0 2))) (show (up '(-inf.0 1 2 1) '(1 0 +inf.0 0))) (show (up '(-inf.0 +inf.0 +inf.0 +inf.0))))
(t (show (ly:skyline-pad (up '(0 1 +inf.0 1)) 1)) (show (ly:skyline-pad (up '(-inf.0 1 +inf.0 1)) 1)) (show (ly:skyline-pad (up '(0 +inf.0 1 +inf.0)) 1/2)))
(t (between (up '(-inf.0 1 +inf.0 1)) (down '(-inf.0 3 +inf.0 3))) (between (up '(0 1 +inf.0 1)) (down '(-inf.0 3 0 3))) (between (up '(0 +inf.0 1 +inf.0)) (down '(0 0 1 0))))
;; inf - inf
(t (between (up '(0 +inf.0 1 +inf.0)) (down)) (between (down) (up '(0 +inf.0 1 +inf.0))) (between (up '(0 +inf.0 1 +inf.0)) (down '(0 +inf.0 1 +inf.0))) (between (up '(0 +inf.0 1 +inf.0)) (down '(0 -inf.0 1 -inf.0))))

;; ---- several buildings ---------------------------------------------------------

;; Apart, touching, overlapping, nested, hidden, identical, same start, same end.
(t (show (up '(0 1 1 1) '(2 3 3 3))) (show (up '(2 3 3 3) '(0 1 1 1))) (show (up '(0 1 1 1) '(1 3 2 3))) (show (up '(0 1 2 1) '(1 3 3 3))))
(t (show (up '(0 1 4 1) '(1 3 2 3))) (show (up '(0 3 4 3) '(1 1 2 1))) (show (up '(0 1 2 1) '(0 1 2 1))) (show (up '(0 1 2 1) '(0 3 1 3))) (show (up '(0 1 2 1) '(1 3 2 3))))
(t (show (up '(0 1 2 1) '(0 1 3 1))) (show (up '(0 1 3 1) '(0 1 2 1))) (show (up '(0 1 2 1) '(2 1 4 1))) (show (up '(0 1 2 1) '(1 1 3 1))) (show (up '(0 2 2 2) '(0 1 3 1) '(0 3 1 3))))
(t (show (down '(0 1 1 1) '(2 3 3 3))) (show (down '(0 1 2 1) '(1 3 3 3))) (show (down '(0 1 4 1) '(1 3 2 3))) (show (down '(0 3 4 3) '(1 1 2 1))) (show (down '(0 -1 2 -1) '(1 -3 3 -3))))
;; Crossing roofs.
(t (show (up '(0 0 4 4) '(0 4 4 0))) (show (down '(0 0 4 4) '(0 4 4 0))) (show (up '(0 0 4 2) '(1 3 3 0))) (show (up '(0 2 8 2) '(2 0 6 4))) (show (up '(0 2 8 2) '(2 4 6 0))))
(t (show (up '(0 0 4 4) '(0 0 4 4))) (show (up '(0 0 4 4) '(0 1 4 5))) (show (up '(0 0 4 4) '(2 2 6 6))) (show (up '(0 0 2 2) '(2 2 4 0) '(1 0 3 0))) (show (up '(0 0 8 4) '(0 4 8 0) '(3 1 5 1) '(2 3 6 3))))
(t (heights (up '(0 0 4 4) '(0 4 4 0)) -1 0 1 2 3 4 5) (heights (up '(0 2 8 2) '(2 0 6 4)) 0 2 3 4 5 6 7 8))
;; Many buildings, enough for more than one pass of the trimming.
(define stairs (map (lambda (i) (list i (modulo (* i 7) 5) (+ i 3) (modulo (* i 7) 5))) (iota 20)))
(t (show (apply up stairs)) (show (apply down stairs)) (show (apply up (reverse stairs))))
(define zigzag (map (lambda (i) (list (* 2 i) (if (even? i) 0 4) (+ 4 (* 2 i)) (if (even? i) 4 0))) (iota 12)))
(t (show (apply up zigzag)) (show (apply down zigzag)) (show (ly:make-skyline zigzag Y UP)))
(t (ly:skyline->points (apply up zigzag) Y) (heights (apply up zigzag) -1 0 1 2 3 4 5 11 25 26 27))

;; ---- merging -------------------------------------------------------------------

(t (show (ly:skyline-merge (up '(0 1 2 1)) (up '(1 3 3 3)))) (show (ly:skyline-merge (up '(1 3 3 3)) (up '(0 1 2 1)))) (show (ly:skyline-merge (down '(0 1 2 1)) (down '(1 3 3 3)))))
(t (show (ly:skyline-merge box box)) (show (ly:skyline-merge (up '(0 0 4 4)) (up '(0 4 4 0)))) (show (ly:skyline-merge (up '(0 1 1 1)) (up '(5 1 6 1)))) (show (ly:skyline-merge (apply up stairs) (apply up zigzag))))
(t (show (ly:skyline-merge (up '(-inf.0 0 +inf.0 0)) (up '(0 1 1 1)))) (show (ly:skyline-merge (up '(0 1 1 1)) (up '(-inf.0 2 +inf.0 2)))) (show (ly:skyline-merge (ly:make-skyline '((0 1 2 1)) X CENTER) (ly:make-skyline '((1 5 3 5)) Y CENTER))))
;; The arguments are not changed.
(define m1 (up '(0 1 2 1)))
(define m2 (up '(1 3 3 3)))
(define m3 (ly:skyline-merge m1 m2))
(t (show m1) (show m2) (eq? m1 m3) (eq? (ly:skyline-pad m1 0) m1))

;; ---- padding -------------------------------------------------------------------

(t (show (ly:skyline-pad box 0)) (show (ly:skyline-pad box 1/2)) (show (ly:skyline-pad box 1)) (show (ly:skyline-pad box 4)) (show (ly:skyline-pad (down '(0 1 2 1)) 0.5)))
(t (show (ly:skyline-pad (up '(0 1 1 1) '(2 3 3 3)) 0.25)) (show (ly:skyline-pad (up '(0 1 1 1) '(2 3 3 3)) 1)) (show (ly:skyline-pad (up '(0 0 4 4) '(0 4 4 0)) 0.5)) (show (ly:skyline-pad (apply up stairs) 0.5)))
(t (heights (ly:skyline-pad box 1) -3 -2 -1.5 -1 0 2 3 3.5 4 5) (show (ly:skyline-pad (ly:skyline-pad box 1) 1)) (show (ly:skyline-pad (up '(0 1 0.5 1)) 2)))
(ly:expect-warning "Cannot have negative horizon padding.  Junking.")
(t (show (ly:skyline-pad box -1)))
(ly:expect-warning "Cannot have negative horizon padding.  Junking.")
(t (show (ly:skyline-pad (up) -0.5)) (show (ly:skyline-pad box -0.0)))
;; Padding that is not a power of two: the slopes are not exactly 1.  The
;; padded stairs and zigzag reach their maximum height at several places,
;; up to rounding errors, so the position of the maximum is not shown:
;; upstream itself gives 4.67 and 13.3 without fused multiply-add, 13.33
;; and 20.7 with it.
(define (outline s) (list (ly:skyline->points s X) (ly:skyline-max-height s)))
(t (rounded (show (ly:skyline-pad box 0.3))) (rounded (outline (ly:skyline-pad (apply down stairs) 1/3))) (rounded (outline (ly:skyline-pad (apply up zigzag) 0.7))))

;; ---- distance and touching point ---------------------------------------------------

(t (between box (down '(0 3 2 3))) (between (down '(0 3 2 3)) box) (between box (down '(5 3 6 3))) (between box (down '(1 -3 4 -3))) (between box (down '(2 0 3 0))) (between box (down '(2.5 0 3 0))))
(t (between box (down '(2.5 0 3 0)) 0) (between box (down '(2.5 0 3 0)) 0.25) (between box (down '(2.5 0 3 0)) 0.5) (between box (down '(2.5 0 3 0)) 1) (between box (down '(4 0 5 0)) 1) (between (down '(4 0 5 0)) box 1))
(t (between (up '(0 0 4 4)) (down '(0 4 4 0))) (between (up '(0 0 4 4)) (down '(0 0 4 4))) (between (up '(0 0 4 4) '(0 4 4 0)) (down '(0 0 4 4) '(0 4 4 0))) (between (apply up stairs) (apply down zigzag)) (between (apply down stairs) (apply up zigzag) 0.5))
(t (between (up '(0 1 1 1) '(2 1 3 1)) (down '(1 0 2 0))) (between (up '(0 1 1 1) '(2 1 3 1)) (down '(1 0 2 0)) 0.5) (between (up '(0 1 1 1) '(2 2 3 2)) (down '(0 0 3 0))) (between (up '(0 2 1 2) '(2 2 3 2)) (down '(0 0 3 0))))
(t (between (ly:make-skyline '((0 1 2 1)) X CENTER) (ly:make-skyline '((0 1 2 1)) Y CENTER)) (between (ly:make-skyline '((0 1 2 1)) Y UP) (ly:make-skyline '((1 5 3 5)) X DOWN) 1/2))
;; Once for the distance, once for the touching point.
(ly:expect-warning "Cannot have negative horizon padding.  Junking.")
(ly:expect-warning "Cannot have negative horizon padding.  Junking.")
(t (between box (down '(2.5 0 3 0)) -1))
(t (rounded (between (apply up stairs) (apply down zigzag) 0.3)) (rounded (between (up '(0 0 3 1)) (down '(1 0 2 5)) 1/7)))

;; ---- pseudo-random buildings -------------------------------------------------------

(define seed 12345)
(define (random-integer n)
  (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648))
  (modulo (quotient seed 65536) n))
;; Calls THUNK N times, in order, and returns the list of the results.
(define (generate n thunk)
  (let loop ((i 0) (acc '()))
    (if (= i n) (reverse acc) (loop (+ i 1) (cons (thunk) acc)))))
;; Multiples of 1/977: no two buildings start at the same place and height.
(define (coordinate)
  (let* ((thousands (random-integer 1000)) (units (random-integer 1000)))
    (/ (- (+ (* 1000 thousands) units) 500000) 977.0)))
(define (flat-segments n)
  (generate n (lambda ()
                (let* ((x (coordinate)) (y (coordinate)) (width (/ (+ 1 (random-integer 30000)) 977.0)))
                  (list x y (+ x width) y)))))
(define (sloped-segments n)
  (generate n (lambda ()
                (let* ((x1 (coordinate)) (y1 (coordinate)) (x2 (coordinate)) (y2 (coordinate)))
                  (list x1 y1 x2 y2)))))

;; Flat roofs involve no rounding, so these agree to the last digit.
(define flat1 (flat-segments 200))
(define flat2 (flat-segments 150))
(t (show (apply up flat1)))
(t (show (apply down flat2)))
(t (show (ly:make-skyline flat2 Y UP)))
(t (show (ly:skyline-merge (apply up flat1) (apply up flat2))))
(t (between (apply up flat1) (apply down flat2)) (between (apply down flat1) (apply up flat2)))
(define flat-sky (apply up flat1))
(t (generate 40 (lambda () (ly:skyline-height flat-sky (coordinate)))))
(t (rounded (show (ly:skyline-pad (apply up flat1) 5.3))))
(t (rounded (between (apply up flat1) (apply down flat2) 3.7)))

(define sloped1 (sloped-segments 120))
(define sloped2 (sloped-segments 100))
(t (rounded (show (apply up sloped1))))
(t (rounded (show (apply down sloped2))))
(t (rounded (show (ly:skyline-merge (apply up sloped1) (apply up sloped2)))))
(t (rounded (show (ly:skyline-pad (apply down sloped1) 11.5))))
(t (rounded (between (apply up sloped1) (apply down sloped2))) (rounded (between (apply down sloped1) (apply up sloped2) 2.5)))
(define sloped-sky (apply down sloped2))
(t (rounded (generate 40 (lambda () (ly:skyline-height sloped-sky (coordinate))))))

;; ---- errors --------------------------------------------------------------------

(t (try (lambda () (ly:make-skyline 5 X UP))) (try (lambda () (ly:make-skyline '((0 0 1 1) . 3) X UP))) (try (lambda () (ly:make-skyline '(5) X UP))) (try (lambda () (ly:make-skyline '((0 0 1)) X UP))))
(t (try (lambda () (ly:make-skyline '((0 0 1 1 2)) X UP))) (try (lambda () (ly:make-skyline '((0 0 1 . 1)) X UP))) (try (lambda () (ly:make-skyline '((0 0 1 a)) X UP))) (try (lambda () (ly:make-skyline '((0 0 1 1+i)) X UP))))
(t (try (lambda () (ly:make-skyline '((0 0 +inf.0 1)) X UP))) (try (lambda () (ly:make-skyline '((-inf.0 0 0 1)) X UP))) (try (lambda () (ly:make-skyline '((0 0 1 1) (-inf.0 2 +inf.0 3)) X UP))))
(t (try (lambda () (ly:make-skyline '() 2 UP))) (try (lambda () (ly:make-skyline '() -1 UP))) (try (lambda () (ly:make-skyline '() 0.0 UP))) (try (lambda () (ly:make-skyline '() 'x UP))))
(t (try (lambda () (ly:make-skyline '() X 2))) (try (lambda () (ly:make-skyline '() X -2))) (try (lambda () (ly:make-skyline '() X 1.0))) (try (lambda () (ly:make-skyline '() X 'up))))
;; The segments are checked first, then the axis, then the direction.
(t (try (lambda () (ly:make-skyline '((0 0 1)) 2 2))) (try (lambda () (ly:make-skyline '() 2 2))))
(t (try (lambda () (ly:skyline->points 1 X))) (try (lambda () (ly:skyline->points box 2))) (try (lambda () (ly:skyline->points box 'x))))
(t (try (lambda () (ly:skyline-height 1 0))) (try (lambda () (ly:skyline-height box 'a))) (try (lambda () (ly:skyline-height box 1+i))) (try (lambda () (ly:skyline-height (cons box box) 0))))
(t (try (lambda () (ly:skyline-max-height 1))) (try (lambda () (ly:skyline-max-height-position '()))) (try (lambda () (ly:skyline-empty? #f))))
(t (try (lambda () (ly:skyline-pad 1 1))) (try (lambda () (ly:skyline-pad box 'a))) (try (lambda () (ly:skyline-pad box "1"))))
(t (try (lambda () (ly:skyline-merge 1 box))) (try (lambda () (ly:skyline-merge box 1))) (try (lambda () (ly:skyline-merge box (down)))) (try (lambda () (ly:skyline-merge (down) (ly:make-skyline '() X CENTER)))))
(t (try (lambda () (ly:skyline-distance 1 (down)))) (try (lambda () (ly:skyline-distance box 1))) (try (lambda () (ly:skyline-distance box (down) 'a))) (try (lambda () (ly:skyline-distance box (down) 1+i))))
(t (try (lambda () (ly:skyline-touching-point 1 (down)))) (try (lambda () (ly:skyline-touching-point box 1))) (try (lambda () (ly:skyline-touching-point box (down) 'a))) (try (lambda () (ly:skyline-touching-point 1 2 'a))))

(ly:check-expected-warnings)
