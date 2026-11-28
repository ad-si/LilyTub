;;; Numeric tower: + - * / for every pair of numeric types (fixnum, bignum,
;;; fraction, flonum, complex) with signed zeros, infinities and NaNs.

(define (show . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; The result of a thunk, or the error key and arguments.
(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key args))))

(define samples
  (list 0 1 -1 7 4611686018427387903 -4611686018427387904 2305843009213693951
        (expt 2 70) (- (expt 2 70)) (expt 2 53) (+ 1 (expt 2 53)) (expt 10 310)
        1/3 -7/2 (/ (expt 10 310) 3)
        0.0 -0.0 1.5 -2.5 1e300 5e-324 +inf.0 -inf.0 +nan.0
        1+2i 1-2i 0.0+0.0i -0.0-0.0i +inf.0+1i 1e300+1e300i 0+1.0i 1.5-0.0i -1-0.0i +nan.0+1i))

(define (table name op)
  (for-each
   (lambda (x)
     (for-each (lambda (y) (show name x y '=> (try (lambda () (op x y))))) samples))
   samples))

(table '+ +)
(table '- -)
(table '* *)
(table '/ /)

;; unary forms
(for-each (lambda (x)
            (show x '=> (try (lambda () (- x))) (try (lambda () (/ x)))
                  (try (lambda () (+ x))) (try (lambda () (* x)))))
          samples)

;; n-ary folds and exact zero / one shortcuts
(show (+) (*) (+ 1 2 3.0) (* 2 3 1/6) (- 10 1 2 3) (/ 1 2 3) (/ 1.0 2 3) (- 0 0.0) (- 0 -0.0) (- 0.0 0)
      (+ 0 -0.0) (+ -0.0 0) (+ -0.0 -0.0) (* 0 -1.5) (* -1 0.0) (* 0 +inf.0) (* 0 +nan.0))
(show (+ 1+2i 1-2i) (* 0 1+2i) (+ 0 0.0+0.0i) (- 1 0.0+0.0i) (- 0 1+2i) (* 1+2i 1-2i) (/ 1+2i 1+2i)
      (- 1.5+2i 1.5+2i) (* 2 1+2i) (* 1/2 1+2i) (/ 1+2i 2) (/ 2 1+2i) (/ (expt 2 70) 1+2i))

;; non-numbers: exact 1 is the multiplicative identity for anything
(for-each
 (lambda (x)
   (show x '=> (try (lambda () (* 1 x))) (try (lambda () (* x 1))) (try (lambda () (* -1 x)))
         (try (lambda () (* 0 x))) (try (lambda () (+ 0 x))) (try (lambda () (+ x 0)))
         (try (lambda () (- x 0))) (try (lambda () (- 0 x))) (try (lambda () (/ x 1)))
         (try (lambda () (/ 1 x))) (try (lambda () (+ x))) (try (lambda () (* x)))
         (try (lambda () (- x))) (try (lambda () (/ x))) (try (lambda () (* 1 1 x)))
         (try (lambda () (+ 1 2 x)))))
 (list 'a "s" #t '(1) 1.5))

;; division by exact and inexact zeros
(for-each (lambda (x)
            (show x '=> (try (lambda () (/ x 0))) (try (lambda () (/ x 0.0))) (try (lambda () (/ x -0.0)))
                  (try (lambda () (/ x 0.0+0.0i)))))
          samples)

;; complex multiplication and division are bit-exact (fused multiply-adds)
(define seed 12345)
(define (random-real)
  (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648))
  (* (- (/ seed 1073741824.0) 1.0) (expt 10.0 (- (modulo seed 13) 6))))
(define (random-complex) (make-rectangular (random-real) (random-real)))
(do ((i 0 (+ i 1))) ((= i 300))
  (let ((x (random-complex)) (y (random-complex)) (r (random-real)))
    (show (* x y) (/ x y) (/ r y) (* r y) (- r y) (/ y) (+ x r))))
