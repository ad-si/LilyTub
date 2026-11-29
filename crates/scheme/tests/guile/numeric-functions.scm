;;; Numeric procedures on every numeric type, including signed zeros,
;;; infinities, NaNs and complex numbers.

(define (show . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The results of a thunk as a list, or the error key and arguments.
(define (try thunk)
  (catch #t (lambda () (call-with-values thunk list)) (lambda (key . args) (cons key args))))

;; The results of the math library differ between platforms in their last
;; digits (up to about 1e-13 relative where `expt' magnifies them), so
;; `approx' rounds an inexact number to 10 significant digits (exactly,
;; adding no differences of its own).  A complex number is rounded
;; relative to its larger part, which turns rounding noise like 1e-17 next to
;; 1.0 into zero.  The zero parts of a complex number lose their sign: unlike
;; glibc, macOS's complex functions don't follow C99 Annex G for signed zeros.
(define (approx z)
  (define (finite-inexact? r) (and (inexact? r) (not (nan? r)) (not (inf? r))))
  (define (unit-for parts)
    (let ((a (apply max 0 (map (lambda (r) (if (finite-inexact? r) (abs (inexact->exact r)) 0)) parts))))
      (and (positive? a)
           (let loop ((k 0))
             (cond ((>= a (expt 10 (+ k 1))) (loop (+ k 1)))
                   ((< a (expt 10 k)) (loop (- k 1)))
                   (else (expt 10 (- k 9))))))))
  (define (round-to r unit)
    (if (and unit (finite-inexact? r)) (exact->inexact (* (round (/ (inexact->exact r) unit)) unit)) r))
  (define (unsigned-zero r) (if (and (finite-inexact? r) (zero? r)) 0.0 r))
  (cond ((not (number? z)) z)
        ((real? z) (if (zero? z) z (round-to z (unit-for (list z)))))
        (else (let ((unit (unit-for (list (real-part z) (imag-part z)))))
                (make-rectangular (unsigned-zero (round-to (real-part z) unit))
                                  (unsigned-zero (round-to (imag-part z) unit)))))))

;; `proc' with its results passed through `approx'.
(define (rounded proc)
  (lambda args
    (call-with-values (lambda () (apply proc args)) (lambda results (apply values (map approx results))))))

(define samples
  (list 0 1 -1 2 7 -8 4611686018427387903 2305843009213693951 2305843009213693953
        (expt 2 70) (- (expt 2 70)) (+ 1 (expt 2 53)) (expt 10 310) (- (expt 3 200))
        1/3 -7/2 5/2 -1/2 2/3 -2/3 (/ (expt 10 310) 3) (/ 1 (expt 10 310))
        0.0 -0.0 0.5 -0.5 1.5 2.5 -2.5 3.0 -4.0 1e300 1e-320 123456.789 +inf.0 -inf.0 +nan.0
        1+2i 1-2i 0.0+0.0i -0.0-0.0i +inf.0+1i 0+1.0i 1.5-0.0i -1-0.0i -4+0.0i 'a))

(define (unary name proc)
  (for-each (lambda (x) (show name x '=> (try (lambda () (proc x))))) samples))

(define (binary name proc args)
  (for-each (lambda (x)
              (for-each (lambda (y) (show name x y '=> (try (lambda () (proc x y))))) args))
            args))

(for-each (lambda (entry) (unary (car entry) (cdr entry)))
          (list (cons 'sqrt (rounded sqrt)) (cons 'exp (rounded exp)) (cons 'log (rounded log))
                (cons 'log10 (rounded log10)) (cons 'sin (rounded sin)) (cons 'cos (rounded cos))
                (cons 'tan (rounded tan)) (cons 'asin (rounded asin)) (cons 'acos (rounded acos))
                (cons 'atan (rounded atan)) (cons 'sinh (rounded sinh)) (cons 'cosh (rounded cosh))
                (cons 'tanh (rounded tanh)) (cons 'asinh (rounded asinh)) (cons 'acosh (rounded acosh))
                (cons 'atanh (rounded atanh)) (cons 'magnitude (rounded magnitude))
                (cons 'angle (rounded angle)) (cons 'real-part real-part)
                (cons 'imag-part imag-part) (cons 'abs abs) (cons 'numerator numerator)
                (cons 'denominator denominator) (cons 'exact->inexact exact->inexact)
                (cons 'inexact->exact inexact->exact) (cons 'round round) (cons 'floor floor)
                (cons 'ceiling ceiling) (cons 'truncate truncate) (cons '1+ 1+) (cons '1- 1-)
                (cons 'integer? integer?) (cons 'rational? rational?) (cons 'real? real?)
                (cons 'complex? complex?) (cons 'exact? exact?) (cons 'inexact? inexact?)
                (cons 'nan? nan?) (cons 'inf? inf?) (cons 'finite? finite?) (cons 'zero? zero?)
                (cons 'positive? positive?) (cons 'negative? negative?) (cons 'odd? odd?)
                (cons 'even? even?) (cons 'exact-integer? exact-integer?)
                (cons 'exact-integer-sqrt exact-integer-sqrt)
                (cons 'logcount logcount) (cons 'integer-length integer-length)
                (cons 'max max) (cons 'min min) (cons 'gcd gcd) (cons 'lcm lcm)))

;; Exponents and divisors small enough for the exact cases.
(define small
  (list 0 1 -1 2 -3 (expt 2 70) 1/3 -7/2 0.0 -0.0 0.5 -2.5 3.0 1e300 +inf.0 +nan.0 1+2i -0.0-0.0i 'a))

(binary 'expt (rounded expt) small)
(binary 'atan (rounded atan) small)
(binary 'make-rectangular make-rectangular small)
(binary 'make-polar (rounded make-polar) small)
(binary 'max max small)
(binary 'min min small)
(binary '= = small)
(binary '< < small)
(binary '>= >= small)
(binary 'eqv? eqv? small)
(binary 'gcd gcd small)
(binary 'lcm lcm small)
(binary 'rationalize rationalize small)
(binary 'quotient quotient small)
(binary 'remainder remainder small)
(binary 'modulo modulo small)
(for-each (lambda (entry) (binary (car entry) (cdr entry) small))
          (list (cons 'floor/ floor/) (cons 'ceiling/ ceiling/) (cons 'truncate/ truncate/)
                (cons 'round/ round/) (cons 'centered/ centered/) (cons 'euclidean/ euclidean/)
                (cons 'floor-quotient floor-quotient) (cons 'ceiling-remainder ceiling-remainder)
                (cons 'euclidean-quotient euclidean-quotient) (cons 'centered-remainder centered-remainder)
                (cons 'round-quotient round-quotient)))

;; `lognot' called directly is compiled to `logxor'
(for-each (lambda (x) (show 'lognot x '=> (try (lambda () (lognot x))))) samples)

;; integer operations
(define integers (list 0 1 -1 6 -8 2305843009213693951 2305843009213693952 (expt 2 70) (- (expt 2 70))
                       (+ 3 (expt 2 80)) 1.0 1/2 'a))
(for-each (lambda (entry) (binary (car entry) (cdr entry) integers))
          (list (cons 'logand logand) (cons 'logior logior) (cons 'logxor logxor)
                (cons 'logtest logtest) (cons 'logbit? logbit?)))
(for-each (lambda (n)
            (for-each (lambda (c) (show 'ash n c '=> (try (lambda () (ash n c))) (try (lambda () (round-ash n c)))))
                      (list 0 1 -1 2 -2 63 -63 100 -100 (- (expt 2 70)) 1.0 'a)))
          integers)
(show (logand) (logior) (logxor) (logand 5) (logand 1.0) (try (lambda () (logand 'a)))
      (bit-extract 6 1 3) (bit-extract (- (expt 2 70)) 60 80) (try (lambda () (bit-extract 1 2 1)))
      (modulo-expt 2 10 1000) (modulo-expt 2 -1 7) (try (lambda () (modulo-expt 2 -1 8))) (modulo-expt 3 3 -7)
      (integer-expt 2 10) (integer-expt 2.0 -3) (try (lambda () (integer-expt 2 1.0))))

;; unary and n-ary forms
(show (try (lambda () (< 'a))) (try (lambda () (= 'a))) (try (lambda () (= 1 1 'a))) (try (lambda () (< 1 2 'a)))
      (try (lambda () (< 2 1 'a))) (try (lambda () (max 1 2 'a))) (try (lambda () (gcd 4 6 'a)))
      (gcd) (lcm) (gcd 4 6 8) (lcm 4 6 8) (max 1 2.0 3) (min 3 2.0 1) (max -0.0 0) (min 0 -0.0))

;; rounding halfway cases and signed zeros
(show (round -0.5) (round 0.5) (round 1.5) (round -1.5) (round 2.5) (round -0.4) (round -0.0)
      (round 4503599627370497.0) (truncate -0.5) (ceiling -0.5) (floor 0.5) (round -5/2) (round 7/2))

;; transcendental functions on pseudo-random arguments
(define seed 4242)
(define (random-real)
  (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648))
  (* (- (/ seed 1073741824.0) 1.0) (expt 10.0 (- (modulo seed 9) 4))))
(do ((i 0 (+ i 1))) ((= i 150))
  (let* ((x (random-real)) (z (make-rectangular x (random-real))))
    (apply show
           (map approx (list (sin x) (cos z) (tan z) (asin x) (acos z) (atan z) (atan x (random-real))
                             (sinh z) (cosh x) (tanh z) (asinh z) (acosh x) (atanh z)
                             (exp z) (log x) (log z) (log10 z) (sqrt x) (sqrt z) (expt x 1/3) (expt z x) (expt x -7)
                             (make-polar x (random-real)) (magnitude z) (angle z))))))
