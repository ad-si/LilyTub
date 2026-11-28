;;; Core special forms, closures, tail calls, dynamic state.

(use-modules (ice-9 receive) (srfi srfi-11) (srfi srfi-17) (srfi srfi-39) (ice-9 optargs))

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; closures and mutation
(define (make-counter)
  (let ((n 0))
    (lambda () (set! n (+ n 1)) n)))
(define c1 (make-counter))
(define c2 (make-counter))
(t (c1) (c1) (c2) (c1))

(define (adder n) (lambda (x) (+ x n)))
(t ((adder 3) 4) (map (adder 10) '(1 2 3)))

;; internal defines, mutual recursion
(define (parity n)
  (define (even? n) (if (= n 0) #t (odd? (- n 1))))
  (define (odd? n) (if (= n 0) #f (even? (- n 1))))
  (list (even? n) (odd? n)))
(t (parity 10) (parity 7))

;; letrec, named let, do
(t (letrec ((fib (lambda (n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2))))))) (fib 20)))
(t (let loop ((i 0) (acc '())) (if (= i 5) (reverse acc) (loop (+ i 1) (cons (* i i) acc)))))
(t (do ((i 0 (+ i 1)) (acc '() (cons i acc))) ((= i 4) acc)))
(t (let* ((x 1) (y (+ x 1)) (z (* y 2))) (list x y z)))

;; closures capture per-iteration bindings
(define procs
  (let loop ((i 0) (acc '()))
    (if (= i 3) (reverse acc) (loop (+ i 1) (cons (lambda () i) acc)))))
(t (map (lambda (p) (p)) procs))
(define procs2 (do ((i 0 (+ i 1)) (acc '() (cons (lambda () i) acc))) ((= i 3) acc)))
(t (map (lambda (p) (p)) procs2))

;; deep tail recursion
(define (count-down n) (if (= n 0) 'done (count-down (- n 1))))
(t (count-down 1000000))
(define (tail-and n) (and #t (if (= n 0) 'and-done (tail-and (- n 1)))))
(t (tail-and 100000))
(define (tail-cond n) (cond ((= n 0) 'cond-done) (else (tail-cond (- n 1)))))
(t (tail-cond 100000))
(define (tail-apply n) (if (= n 0) 'apply-done (apply tail-apply (list (- n 1)))))
(t (tail-apply 100000))
;; deep non-tail recursion
(define (build n) (if (= n 0) '() (cons n (build (- n 1)))))
(t (length (build 50000)))

;; cond, case, when, unless, and, or
(t (cond ((assv 2 '((1 . a) (2 . b))) => cdr) (else 'none)))
(t (cond (#f 1) ((+ 1 1)) (else 3)))
(t (case 3 ((1 2) 'low) ((3 4) 'mid) (else 'high)) (case 'x ((y) 1) (else 2)) (case 5 ((1) 'a)))
(t (when #t 1 2) (unless #f 3 4) (when #f 1) (and) (or) (and 1 2) (or #f 3) (and 1 #f 2))

;; quasiquote
(define x 5)
(t `(a ,x ,@(list 1 2) b) `(1 . ,x) `#(1 ,x) `(a `(b ,(c ,x))) `,x `(,@'() . tail))

;; optional and keyword arguments
(define* (f a #:optional (b 2) #:key (c 3) d #:rest r) (list a b c d r))
(t (f 1) (f 1 5) (f 1 5 #:c 7) (f 1 #:d 9) (f 1 2 #:c 3 #:d 4))
(define* (g #:key (x 1) (y (* x 2))) (list x y))
(t (g) (g #:x 5) (g #:y 1 #:x 2))
(define (h a . rest) (list a rest))
(t (h 1) (h 1 2 3))
(t ((lambda args args)) ((lambda args args) 1 2))
(define opt (lambda* (a #:optional b) (list a b)))
(t (opt 1) (opt 1 2))

;; case-lambda
(define cl (case-lambda ((a) (list 'one a)) ((a b) (list 'two a b)) ((a . rest) (list 'many a rest))))
(t (cl 1) (cl 1 2) (cl 1 2 3))

;; multiple values
(t (call-with-values (lambda () (values 1 2 3)) list))
(t (receive (a . rest) (values 1 2 3) (list a rest)))
(t (let-values (((a b) (values 1 2)) ((c) (values 3))) (list a b c)))
(define-values (v1 v2) (values 'x 'y))
(t v1 v2)

;; dynamic-wind, catch, throw
(define trace '())
(define (note x) (set! trace (cons x trace)))
(t (catch 'boom
     (lambda () (dynamic-wind (lambda () (note 'in)) (lambda () (throw 'boom 1 2)) (lambda () (note 'out))))
     (lambda (key . args) (list key args))))
(t (reverse trace))
(t (catch #t (lambda () (error "bad thing" 1 'two "three")) (lambda args args)))
(t (catch 'a (lambda () (catch 'b (lambda () (throw 'a 1)) (lambda args 'wrong))) (lambda args (list 'right args))))
(t (false-if-exception (car '())) (false-if-exception 5))
(t (call/cc (lambda (k) (+ 1 (k 42)))))
(t (call-with-current-continuation (lambda (k) (for-each (lambda (x) (if (negative? x) (k x))) '(1 -2 3)) 'none)))
(t (with-throw-handler #t (lambda () 'fine) (lambda args 'handler)))

;; fluids and parameters
(define fl (make-fluid 1))
(t (fluid-ref fl) (with-fluids ((fl 2)) (fluid-ref fl)) (fluid-ref fl))
(define p (make-parameter 10))
(t (p) (parameterize ((p 20)) (p)) (p))
(define p2 (make-parameter 1 (lambda (x) (* x 2))))
(t (p2) (parameterize ((p2 5)) (p2)))

;; promises
(define count 0)
(define pr (delay (begin (set! count (+ count 1)) count)))
(t (force pr) (force pr) count)

;; apply
(t (apply + 1 2 '(3 4)) (apply list '()) (apply max '(3 1 2)))

;; equivalence
(t (eq? 'a 'a) (eqv? 1.5 1.5) (eq? '() '()) (equal? "ab" "ab") (eqv? "ab" "ab") (equal? '(1 #(2 "x")) '(1 #(2 "x")))
   (equal? 1 1.0) (eqv? 2/3 2/3) (eqv? 100000000000000000000 100000000000000000000))

;; set! on captured and global variables
(define glob 1)
(define (bump!) (set! glob (+ glob 1)) glob)
(t (bump!) (bump!) glob)
(define (acc-test)
  (let ((total 0))
    (for-each (lambda (x) (set! total (+ total x))) '(1 2 3))
    total))
(t (acc-test))

;; procedure properties
(define (named a b) a)
(t (procedure-name named) (procedure? named) (procedure? car) (procedure? 'car))
(set-procedure-property! named 'custom 42)
(t (procedure-property named 'custom) (procedure-property named 'missing))
(define (documented) "The docstring." 1)
(t (procedure-documentation documented))

;; object properties and generalized set!
(define prop (make-object-property))
(set! (prop 'thing) 'value)
(t (prop 'thing) (prop 'other))
(set-object-property! 'sym 'key 1)
(t (object-property 'sym 'key) (object-property 'sym 'nokey))
(define cell (list 1 2))
(set! (car cell) 10)
(t cell)

;; while with break and continue
(define (while-test)
  (let ((i 0) (seen '()))
    (while (< i 10)
      (set! i (+ i 1))
      (if (odd? i) (continue))
      (if (> i 6) (break))
      (set! seen (cons i seen)))
    (reverse seen)))
(t (while-test))

;; hooks
(define hk (make-hook 1))
(add-hook! hk (lambda (x) (note (list 'first x))))
(add-hook! hk (lambda (x) (note (list 'second x))) #t)
(set! trace '())
(run-hook hk 7)
(t (reverse trace))

;; eval
(t (eval '(+ 1 2) (current-module)) (primitive-eval '(* 2 3)) (eval-string "(- 10 4)"))

;; equivalence predicates are n-ary
(write (list (eq?) (eq? 'a) (eq? 'a 'a 'a) (eq? 'a 'a 'b) (eqv? 1.5 1.5 1.5) (eqv? 1 1 2) (equal? "a" "a" "a") (equal? '(1) '(1) '(2))))
(newline)
(write (procedure-minimum-arity eq?))
(newline)
(catch #t (lambda () (module-ref (current-module) 'no-such-variable-zzz)) (lambda (k . a) (write (list k (car a) (cadr a) (car (caddr a))))))
(newline)

;; #t / #f need no delimiter after them (ice-9/read.scm read-boolean)
(define (read-all s) (call-with-input-string s (lambda (p) (let lp ((out '())) (let ((x (read p))) (if (eof-object? x) (reverse out) (lp (cons x out))))))))
(write (map read-all '("#t}" "#f}" "#true1" "#falsex" "#tru" "#TRUE" "#F" "#T" "#fa" "#f32(1 2)" "#f64(1.5)" "(#t#f)" "#tx")))
(newline)
