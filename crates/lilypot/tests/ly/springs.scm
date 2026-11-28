;;; Springs and the spring-and-rod solver.
;;;
;;; Not here, because GNU LilyPond crashes or reads outside its array:
;;; rods that are not lists of at least three elements, and rods that end
;;; beyond the last spring.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; Inexact numbers rounded to six decimals: the last digits depend on
;; whether the compiler fuses multiply-add (it does on arm64, not on x86-64).
;; Only used where the numbers are not small multiples of powers of two.
(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (+ 0.0 (/ (round (* x 1e6)) 1e6)))
        (else x)))

;; The key, message and arguments of an error; not the name of the
;; procedure, which GNU LilyPond derives from its C++ function names.
(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

;; Announces a message that the next expressions must cause COUNT times.
(define (expect count message)
  (if (> count 0)
      (begin (ly:expect-warning message) (expect (- count 1) message))))

(define solve ly:solve-spring-rod-problem)

;; ---- springs -----------------------------------------------------------------

(define s (ly:make-spring 2 1))
(t s (ly:spring? s) (ly:spring? 1) (ly:spring? '()) (ly:spring? (list s)) (equal? s s) (equal? s (ly:make-spring 2 1)) (eq? s (ly:make-spring 2 1)))
(t (ly:spring? (ly:make-spring 0 0)) (ly:spring? (ly:make-spring 1/2 3)) (ly:spring? (ly:make-spring 2.5 0.25)) (ly:spring? (ly:make-spring 1 100)) (ly:spring? (ly:make-spring 1e300 1e-300)))
(expect 1 "insane spring distance requested, ignoring it")
(t (ly:spring? (ly:make-spring -1 0)))
(expect 1 "insane spring min_distance requested, ignoring it")
(t (ly:spring? (ly:make-spring 1 -1)))
(expect 1 "insane spring distance requested, ignoring it")
(expect 1 "insane spring min_distance requested, ignoring it")
(t (ly:spring? (ly:make-spring +inf.0 -inf.0)))
(expect 1 "insane spring distance requested, ignoring it")
(expect 1 "insane spring min_distance requested, ignoring it")
(t (ly:spring? (ly:make-spring +nan.0 +nan.0)))

;; The setters change their argument and return a new spring.
(define s2 (ly:spring-set-inverse-compress-strength! s 3))
(define s3 (ly:spring-set-inverse-stretch-strength! s 1/2))
(t (ly:spring? s2) (ly:spring? s3) (eq? s s2) (eq? s s3) (eq? s2 s3) (equal? s s2))
(t (ly:spring? (ly:spring-set-inverse-compress-strength! s 0)) (ly:spring? (ly:spring-set-inverse-stretch-strength! s 0.0)) (ly:spring? (ly:spring-set-inverse-stretch-strength! s 1e300)))
(expect 3 "insane spring constant")
(t (ly:spring? (ly:spring-set-inverse-compress-strength! s -1)) (ly:spring? (ly:spring-set-inverse-compress-strength! s +inf.0)) (ly:spring? (ly:spring-set-inverse-compress-strength! s +nan.0)))
(expect 3 "insane spring constant")
(t (ly:spring? (ly:spring-set-inverse-stretch-strength! s -1/2)) (ly:spring? (ly:spring-set-inverse-stretch-strength! s -inf.0)) (ly:spring? (ly:spring-set-inverse-stretch-strength! s +nan.0)))

(t (try (lambda () (ly:make-spring 'a 1))) (try (lambda () (ly:make-spring 1 "2"))) (try (lambda () (ly:make-spring '() '()))) (try (lambda () (ly:make-spring 1+i 1))) (try (lambda () (ly:make-spring 1 1+i))))
(t (try (lambda () (ly:spring-set-inverse-compress-strength! 1 1))) (try (lambda () (ly:spring-set-inverse-compress-strength! s 'a))) (try (lambda () (ly:spring-set-inverse-compress-strength! s 1+i))))
(t (try (lambda () (ly:spring-set-inverse-stretch-strength! '() 1))) (try (lambda () (ly:spring-set-inverse-stretch-strength! s #f))) (try (lambda () (ly:spring-set-inverse-stretch-strength! s 2-i))))

;; ---- no springs ----------------------------------------------------------------

(t (solve '() '() 10 #f) (solve '() '((0 1 1)) 0 #t) (solve '() 5 'x 'y))

;; ---- stretching and compressing ---------------------------------------------------

;; Springs are (ideal inverse-strength), rods are (left right distance).
(define one '((1 1)))
(define three '((1 1) (2 2) (1 1)))
(define rod '((0 1 0)))
(t (solve one rod 10 #f) (solve one rod 1 #f) (solve one rod 0.5 #f) (solve one rod 0 #f) (solve one rod -1 #f) (solve one rod 1/2 #f))
(t (solve three rod 4 #f) (solve three rod 8 #f) (solve three rod 2 #f) (solve three rod 1 #f) (solve three rod 0 #f) (solve three rod -4 #f))
(t (solve three rod 4 #t) (solve three rod 8 #t) (solve three rod 2 #t) (solve three rod 0 #t))
;; Only #t makes the line ragged.
(t (solve three rod 8 'yes) (solve three rod 8 1) (solve three rod 8 '()) (solve three rod 2 "ragged"))
;; Different strengths; a spring that is twice as flexible moves twice as much.
(t (solve '((1 1) (1 2) (1 4)) rod 10 #f) (solve '((1 1) (1 2) (1 4)) rod 2 #f) (solve '((1 1) (1 2) (1 4)) rod 1.25 #f) (solve '((1 1) (1 2) (1 4)) rod 0.5 #f))
(t (solve '((4 1) (4 2) (4 4)) rod 10 #f) (solve '((4 1) (4 2) (4 4)) rod 6 #f) (solve '((4 1) (4 2) (4 4)) rod 5 #f) (solve '((4 1) (4 2) (4 4)) rod 2 #f) (solve '((4 1) (4 2) (4 4)) rod 0 #f))
(t (solve '((1/2 1/4) (3/2 1/2)) rod 3 #f) (solve '((0.5 0.25) (1.5 0.5)) rod 3 #f) (solve '((0 1) (0 1)) rod 4 #f) (solve '((0 1) (0 1)) rod 0 #f) (solve '((0 1) (0 1)) rod -1 #f))
;; Springs without any flexibility: a very large force if they must stretch.
(t (solve '((1 0) (2 0)) rod 3 #f) (solve '((1 0) (2 0)) rod 4 #f) (solve '((1 0) (2 0)) rod 2 #f) (solve '((1 0) (2 2)) rod 5 #f) (solve '((1 0) (2 2)) rod 2 #f) (solve '((1 0) (2 2)) rod 1/2 #f))
(t (solve '((0 0)) rod 0 #f) (solve '((0 0)) rod 1 #f) (solve '((0 0) (0 0)) rod 1 #t) (solve '((0 0)) rod -1 #f))

;; ---- rods ------------------------------------------------------------------------

(t (solve three '((0 1 2)) 4 #f) (solve three '((0 1 2)) 8 #f) (solve three '((0 1 2)) 3 #f) (solve three '((0 1 2)) 2 #f) (solve three '((0 1 2)) 1 #f))
(t (solve three '((0 3 4)) 4 #f) (solve three '((0 3 4)) 3 #f) (solve three '((0 3 6)) 4 #f) (solve three '((0 3 6)) 6 #f) (solve three '((0 3 6)) 8 #f) (solve three '((0 3 6)) 8 #t))
(t (solve three '((0 2 4) (1 3 4)) 4 #f) (solve three '((0 2 4) (1 3 4)) 6 #f) (solve three '((0 2 4) (1 3 4)) 16 #f) (solve three '((1 2 3) (0 3 5)) 4 #f) (solve three '((0 3 5) (1 2 3)) 4 #f) (solve three '((0 1 1/2) (1 2 1/2) (2 3 1/2)) 2 #f))
;; Rods that are already satisfied, empty, backwards or negative.
(t (solve three '((0 1 0.5)) 2 #f) (solve three '((1 1 100)) 2 #f) (solve three '((2 1 100)) 2 #f) (solve three '((3 0 100)) 2 #f) (solve three '((0 3 -5)) 2 #f) (solve three '((0 0 0)) 4 #f))
;; More elements than needed, and exact distances.
(t (solve three '((0 1 2 extra) (1 2 5/2 "more" stuff)) 4 #f) (solve three '((0 3 9/2)) 4 #f))
;; A rod over springs that cannot stretch lengthens them.
(t (solve '((1 0) (3 0)) '((0 2 8)) 8 #f) (solve '((1 0) (3 0)) '((0 2 8)) 10 #f) (solve '((1 0) (3 0)) '((0 2 8)) 4 #f) (solve '((1 0) (3 0) (1 1)) '((0 1 2)) 6 #f) (solve '((0 0) (0 0) (1 1)) '((0 2 3)) 6 #f) (solve '((0 0) (0 0)) '((0 2 3) (0 1 2)) 2 #f))
(expect 1 "ignoring weird minimum distance")
(t (solve three '((0 3 +inf.0)) 4 #f))
(expect 2 "ignoring weird minimum distance")
(t (solve three '((0 1 -inf.0) (0 2 +nan.0) (0 1 2)) 4 #f))

;; ---- bad springs -----------------------------------------------------------------

(expect 1 "insane spring distance requested, ignoring it")
(t (solve '((-1 1) (2 2)) rod 4 #f))
(expect 2 "insane spring constant")
(t (solve '((1 -1) (2 2)) rod 4 #f))
(expect 1 "insane spring distance requested, ignoring it")
(expect 2 "insane spring constant")
(t (solve '((+inf.0 +inf.0) (2 2)) rod 4 #f))
(expect 1 "insane spring distance requested, ignoring it")
(expect 2 "insane spring constant")
(t (solve '((+nan.0 +nan.0)) rod 4 #f))

;; ---- unusual lengths -------------------------------------------------------------

;; An infinite force is "cruelty to springs", once for each spring.
(expect 3 "cruelty to springs")
(t (solve three rod +inf.0 #f))
(t (solve three rod +inf.0 #t) (solve three rod -inf.0 #f) (solve three rod -inf.0 #t) (solve three rod +nan.0 #f) (solve three rod +nan.0 #t))
(t (solve three rod 1e300 #f) (solve three rod 1e-300 #f) (solve three rod 100000000000000000000 #f) (solve one rod 12345678901234567890/1234567890123456789 #f))

;; ---- larger problems -------------------------------------------------------------

(define seed 2026)
(define (random-integer n)
  (set! seed (modulo (+ (* seed 1103515245) 12345) 2147483648))
  (modulo (quotient seed 65536) n))
;; Calls THUNK N times, in order, and returns the list of the results.
(define (generate n thunk)
  (let loop ((i 0) (acc '()))
    (if (= i n) (reverse acc) (loop (+ i 1) (cons (thunk) acc)))))

;; Multiples of 1/8, so that nothing is rounded: these agree to the last digit.
(define (exact-problem)
  (let* ((n (+ 1 (random-integer 8)))
         (springs (generate n (lambda ()
                                (let* ((ideal (/ (random-integer 33) 8)) (strength (/ (expt 2 (random-integer 4)) 4)))
                                  (list ideal strength)))))
         (rods (generate (+ 1 (random-integer 3))
                         (lambda ()
                           (let* ((left (random-integer n)) (right (+ left 1 (random-integer (- n left)))) (distance (/ (random-integer 65) 8)))
                             (list left right distance)))))
         (length (* 4 (random-integer 12)))
         (ragged (= 0 (random-integer 3))))
    (list springs rods length ragged)))
(for-each (lambda (problem) (t problem (apply solve problem))) (generate 40 exact-problem))

;; Arbitrary numbers.  With up to 20 springs, the order in which springs
;; that block under the same force are handled is the same everywhere.
(define (problem)
  (let* ((n (+ 1 (random-integer 20)))
         (springs (generate n (lambda ()
                                (let* ((ideal (/ (random-integer 5000) 977.0)) (strength (/ (random-integer 3000) 613.0)))
                                  (list ideal strength)))))
         (rods (generate (+ 1 (random-integer 6))
                         (lambda ()
                           (let* ((left (random-integer n)) (right (+ left 1 (random-integer (- n left)))) (distance (/ (random-integer 20000) 977.0)))
                             (list left right distance)))))
         (length (/ (random-integer 80000) 977.0))
         (ragged (= 0 (random-integer 4))))
    (list springs rods length ragged)))
(for-each (lambda (problem) (t (rounded (apply solve problem)))) (generate 60 problem))

;; Many springs that all block under different forces, and one short rod.
(define (big-problem)
  (let* ((n (+ 30 (random-integer 40)))
         (springs (generate n (lambda ()
                                (let* ((ideal (/ (+ 1 (random-integer 5000)) 977.0)) (strength (/ (+ 1 (random-integer 3000)) 613.0)))
                                  (list ideal strength)))))
         (left (random-integer n))
         (distance (/ (random-integer 3000) 977.0))
         (length (/ (random-integer 400000) 977.0))
         (ragged (= 0 (random-integer 4))))
    (list springs (list (list left (+ left 1) distance)) length ragged)))
(for-each (lambda (problem) (t (rounded (apply solve problem)))) (generate 12 big-problem))

;; ---- errors ----------------------------------------------------------------------

(t (try (lambda () (solve 5 rod 10 #f))) (try (lambda () (solve '((1 1) . 5) rod 10 #f))) (try (lambda () (solve "springs" rod 10 #f))))
;; There must be at least one rod.
(t (try (lambda () (solve one '() 10 #f))) (try (lambda () (solve one 5 10 #f))) (try (lambda () (solve one '((0 1 1) . 4) 10 #f))))
(t (try (lambda () (solve one rod 'x #f))) (try (lambda () (solve one rod "10" #f))) (try (lambda () (solve one rod 1+i #f))))
;; The lists are checked before the length, the length before the elements.
(t (try (lambda () (solve 5 '() 'x #f))) (try (lambda () (solve one '() 'x #f))) (try (lambda () (solve '(1) rod 'x #f))))
(t (try (lambda () (solve '(1) rod 10 #f))) (try (lambda () (solve '((1)) rod 10 #f))) (try (lambda () (solve '((1 . 2)) rod 10 #f))) (try (lambda () (solve '(()) rod 10 #f))))
(t (try (lambda () (solve '((a 1)) rod 10 #f))) (try (lambda () (solve '((1 a)) rod 10 #f))) (try (lambda () (solve '((1 1) (1+i 1)) rod 10 #f))) (try (lambda () (solve '((1 "1")) rod 10 #f))))
(t (try (lambda () (solve one '((-1 1 1)) 10 #f))) (try (lambda () (solve one '((0 -1 1)) 10 #f))) (try (lambda () (solve one '((1.0 1 1)) 10 #f))) (try (lambda () (solve one '((0 1/2 1)) 10 #f))))
(t (try (lambda () (solve one '((a 1 1)) 10 #f))) (try (lambda () (solve one '((0 b 1)) 10 #f))) (try (lambda () (solve one '((0 1 c)) 10 #f))) (try (lambda () (solve one '((0 1 1+i)) 10 #f))))
(t (try (lambda () (solve one '((18446744073709551616 0 1)) 10 #f))) (try (lambda () (solve one '((0 18446744073709551616 1)) 10 #f))) (try (lambda () (solve one '((0)) 10 #f))) (try (lambda () (solve one '((0 1 1) (0)) 10 #f))))
;; A huge left end is fine as long as the rod is backwards.
(t (solve one '((18446744073709551615 0 1)) 10 #f) (solve one '((9223372036854775808 1 1)) 10 #f))

(ly:check-expected-warnings)
