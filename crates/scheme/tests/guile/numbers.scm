;;; Numeric tower: arithmetic, exactness, printing, parsing.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; `x' rounded to 10 significant digits if it is a nonzero finite flonum.
;; The rounding is exact, so it adds no platform differences of its own.
(define (approx x)
  (if (and (real? x) (inexact? x) (not (zero? x)) (not (nan? x)) (not (inf? x)))
      (let* ((q (inexact->exact x))
             (a (abs q))
             (k (let loop ((k 0))
                  (cond ((>= a (expt 10 (+ k 1))) (loop (+ k 1)))
                        ((< a (expt 10 k)) (loop (- k 1)))
                        (else k))))
             (unit (expt 10 (- k 9))))
        (exact->inexact (* (round (/ q unit)) unit)))
      x))

;; printing of flonums
(t 1.0 0.5 100.0 1e6 1e7 1e10 1e20 1e21 1.5e21 12345678.9 123456789012345678901.0 12345678901234567890.0)
(t 0.1 0.001 0.0001 0.00099 1e-7 1.5e-7 1.234e-5 -0.0 (/ 1. 3) 1e100 5e-324 1.7976931348623157e308)
(t (/ 0. 0.) (/ 1. 0.) (/ -1. 0.) 3.14159 0.0025 0.000123 -2.5 -1e-10 123.456 1234567.0 12345678.0)

;; exact arithmetic
(t (+ 1 2) (- 5) (* 3 4) (/ 6 3) (/ 1 3) (/ 6 4) (/ -3 6) (+ 1/2 1/3) (* 2/3 3/2) (- 1/2 1/2))
(t (expt 2 10) (expt 2 100) (expt 2 -2) (expt 1/2 3) (expt 2.0 3) (expt 2 0.5) (expt 0 0) (expt 10 20))
(t (* 99999999999 99999999999) (+ 4611686018427387903 1) (- -4611686018427387904 1) (* 4611686018427387904 2))
(t (quotient 7 2) (quotient -7 2) (remainder 7 2) (remainder -7 2) (modulo 7 2) (modulo -7 2) (modulo 7 -2))
(t (gcd 12 18) (gcd) (gcd -4 6) (lcm 4 6) (lcm) (abs -5) (abs 5.5) (abs -1/2))
(t (max 1 2 3) (min 1 2 3) (max 1 2.0) (min 1 2.0) (max 1/2 1/3))
(t (1+ 5) (1- 5) (numerator 6/4) (denominator 6/4) (numerator 5) (denominator 5))

;; inexact contagion
(t (+ 1 2.0) (* 1.0 0) (* 0 1.5) (+ 1/2 0.5) (- 0.5 1/2) (/ 1.0 3) (/ 9 3.0))
(t (exact->inexact 1/3) (exact->inexact 1/7) (inexact->exact 0.5) (inexact->exact 2.0) (inexact->exact 0.1) (inexact->exact 2.5))

;; rounding
(t (floor 2.7) (ceiling 2.2) (round 2.5) (round 3.5) (round -2.5) (truncate -2.7) (round 7/2) (floor 7/2) (ceiling 7/2) (truncate -7/2) (round 5/2))
(t (floor 3) (round 3) (inexact->exact (floor 2.7)) (inexact->exact (round 2.5)))

;; predicates
(t (number? 1) (number? 'a) (integer? 1) (integer? 1.0) (integer? 1.5) (integer? 1/2) (rational? 1.5) (rational? (/ 1. 0.)) (real? 1/2))
(t (exact? 1) (exact? 1/2) (exact? 1.0) (inexact? 1.0) (zero? 0) (zero? 0.0) (zero? 1) (positive? 1) (negative? -1/2) (odd? 3) (even? 3) (even? 0))
(t (exact-integer? 5) (exact-integer? 5.0) (nan? (/ 0. 0.)) (inf? (/ 1. 0.)))

;; comparison
(t (= 1 1.0) (= 1/2 0.5) (< 1 3/2 2.0) (< 1 1) (<= 1 1 2) (> 3 2 1) (>= 3 3 4) (= 1 2) (< 1/3 0.34))
(t (eqv? 1 1.0) (equal? 1/2 0.5) (eqv? 0.0 -0.0) (= 0.0 -0.0))

;; transcendental functions
(t (sqrt 16) (sqrt 15) (sqrt 1/4) (sqrt 2.25) (sqrt 0) (exp 0) (log 1) (sin 0) (cos 0) (atan 1 1) (atan 0 1) (exact->inexact (atan 1)))
;; Rounded, since their last digits differ between the platforms' math libraries
(apply t (map approx (list (exp 1) (log 2.718281828459045) (sin 1.0) (cos 1.0) (tan 1.0) (asin 0.5) (acos 0.5) (atan 0.5))))
(t (sqrt -4) (sqrt -2.0))

;; conversion
(t (number->string 255) (number->string 255 16) (number->string 1.5) (number->string 1/3) (number->string -42))
(t (string->number "42") (string->number "-17") (string->number "1.5") (string->number "1e3") (string->number ".5")
   (string->number "-.5e2") (string->number "1/2") (string->number "#x1F") (string->number "ff" 16) (string->number "abc")
   (string->number "+") (string->number "-") (string->number "1.") (string->number "#e1.5") (string->number "#i1/2")
   (string->number "") (string->number "1 2") (string->number "+inf.0") (string->number "-inf.0") (string->number "1e") (string->number "12abc"))

;; bit operations
(t (logand 12 10) (logior 12 10) (logxor 12 10) (lognot 0) (ash 1 10) (ash 1024 -3) (ash -8 -1) (logbit? 2 4) (logtest 6 1) (ash 1 70))

;; exact integer division results
(t (exact->inexact 12345678901234567890) (* 1.0 100000000000000000000) (quotient (expt 10 30) (expt 10 10)) (remainder (expt 10 30) 7))
(t (exact-integer-sqrt 17))
(call-with-values (lambda () (floor/ 7 2)) t)
(call-with-values (lambda () (truncate/ -7 2)) t)
(t (floor-quotient -7 2) (floor-remainder -7 2) (truncate-quotient -7 2) (truncate-remainder -7 2))

;; errors
(define (try thunk) (catch #t thunk (lambda (key . args) key)))
(t (try (lambda () (/ 1 0))) (try (lambda () (+ 'a 1))) (try (lambda () (quotient 1 0))) (try (lambda () (/ 1.0 0))) (/ 1.0 0.0) (try (lambda () (modulo 5 0))))
