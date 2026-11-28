;;; Macros: syntax-rules, syntax-case, defmacro, match.

(use-modules (ice-9 match))

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; syntax-rules: basics, literals, ellipses
(define-syntax swap!
  (syntax-rules ()
    ((_ a b) (let ((tmp a)) (set! a b) (set! b tmp)))))
(define tmp 1)
(define other 2)
(swap! tmp other)
(t tmp other)

(define-syntax my-or
  (syntax-rules ()
    ((_) #f)
    ((_ e) e)
    ((_ e r ...) (let ((t e)) (if t t (my-or r ...))))))
(define t2 5)
(t (my-or #f t2) (let ((t 7)) (my-or #f t)))

(define-syntax my-let
  (syntax-rules ()
    ((_ ((name val) ...) body1 body2 ...) ((lambda (name ...) body1 body2 ...) val ...))))
(t (my-let ((a 1) (b 2)) (+ a b)))

(define-syntax for
  (syntax-rules (in)
    ((_ x in lst body ...) (for-each (lambda (x) body ...) lst))))
(define acc '())
(for y in '(1 2 3) (set! acc (cons (* y y) acc)))
(t acc)

(define-syntax nested
  (syntax-rules ()
    ((_ (a b ...) ...) '((b ... a) ...))))
(t (nested (1 2 3) (4) (5 6)))

(define-syntax tail-pattern
  (syntax-rules ()
    ((_ a ... z) '(z a ...))))
(t (tail-pattern 1 2 3 4))

(define-syntax dotted
  (syntax-rules ()
    ((_ a . rest) '(a rest))))
(t (dotted 1 2 3))

(define-syntax-rule (twice e) (begin e e))
(define n 0)
(twice (set! n (+ n 1)))
(t n)

;; custom ellipsis and macro-defining macros
(define-syntax def-getter
  (syntax-rules ::: ()
    ((_ name val)
     (define-syntax name
       (syntax-rules ()
         ((_ args ...) (list val args ...)))))))
(def-getter get-five 5)
(t (get-five 1 2))

;; literal ellipsis escape
(define-syntax be-like-begin
  (syntax-rules ()
    ((_ name)
     (define-syntax name
       (syntax-rules ()
         ((_ expr (... ...)) (begin expr (... ...))))))))
(be-like-begin sequence)
(t (sequence 1 2 3))

;; hygiene: macro-introduced references see definition-site bindings
(define (helper x) (* x 100))
(define-syntax-rule (use-helper v) (helper v))
(t (let ((helper (lambda (x) 'shadowed))) (use-helper 2)))
(define-syntax-rule (my-if c a b) (cond (c a) (else b)))
(t (let ((else #f)) (my-if #f 1 2)))

;; defmacro / define-macro
(define-macro (unless2 c . body) `(if ,c #f (begin ,@body)))
(t (unless2 #f 1 2) (unless2 #t 1))
(defmacro inc! (v) `(set! ,v (+ ,v 1)))
(define m 1)
(inc! m)
(t m)

;; syntax-case
(define-syntax swap2!
  (lambda (stx)
    (syntax-case stx ()
      ((_ a b) #'(let ((tmp a)) (set! a b) (set! b tmp))))))
(define p 1)
(define q 2)
(swap2! p q)
(t p q)

(define-syntax my-assert
  (lambda (stx)
    (syntax-case stx ()
      ((_ condition)
       #'(if (not condition) (list 'failed 'condition) 'ok))
      ((_ condition message)
       #'(if (not condition) (list 'failed 'condition message) 'ok)))))
(t (my-assert (= 1 1)) (my-assert (= 1 2)) (my-assert (= 1 2) "msg"))

(define-syntax string-first
  (lambda (stx)
    (syntax-case stx ()
      ((_ first . rest)
       (string? (syntax->datum #'first))
       #''string)
      ((_ first . rest)
       #''other))))
(t (string-first "a" 1) (string-first 1 "a"))

(define-syntax define-getter
  (lambda (stx)
    (syntax-case stx ()
      ((_ name)
       (with-syntax ((getter (datum->syntax #'name
                                            (string->symbol
                                             (string-append "get-" (symbol->string (syntax->datum #'name)))))))
         #'(define (getter) 'name))))))
(define-getter widget)
(t (get-widget))

(define-syntax my-list
  (lambda (stx)
    (syntax-case stx ()
      ((_ e ...)
       #`(list #,@(map (lambda (x) #`(* 2 #,x)) #'(e ...)))))))
(t (my-list 1 2 3))

(define-syntax count-args
  (lambda (stx)
    (syntax-case stx ()
      ((_ arg ...) (length #'(arg ...))))))
(t (count-args a b c d))

(define-syntax with-helper
  (lambda (stx)
    (define (double x) #`(* 2 #,x))
    (syntax-case stx ()
      ((_ e) (double #'e)))))
(t (with-helper 21))

(define-syntax find-name
  (lambda (stx)
    (syntax-case stx ()
      ((_ binding)
       #`'#,(let loop ((form #'binding))
              (syntax-case form ()
                ((head . tail) (loop #'head))
                (name #'name)))))))
(t (find-name (((deep a) b) c)) (find-name plain))

;; let-syntax
(t (let-syntax ((foo (syntax-rules () ((_ x) (* x 2))))) (foo 21)))

;; internal macro definitions
(define (uses-internal-macro x)
  (define-syntax-rule (sq v) (* v v))
  (sq x))
(t (uses-internal-macro 9))

;; match
(t (match '(1 2 3) ((a b c) (list c b a))))
(t (match '(1 2 3) ((a . rest) (list a rest))))
(t (match '(1 2 3) ((a ...) a)))
(t (match '((1 a) (2 b)) (((n s) ...) (list n s))))
(t (match 5 ((? even?) 'even) ((? odd? x) (list 'odd x))))
(t (match '(a 1) (('a x) (list 'sym-a x)) (_ 'no)))
(t (match "str" ("str" 'matched) (_ 'no)))
(t (match '(1 . 2) ((x . y) (+ x y))))
(t (match #(1 2 3) (#(a b c) (+ a b c))))
(t (match '(1 2) ((or (1 x) (x 1)) x)))
(t (match 3 ((and x (? number?)) (* x 2))))
(t (match '(1 2 3 4) ((a b ... z) (list a b z))))
(t (match '() (() 'empty) (_ 'other)))
(t (match #f (#f 'false) (_ 'other)) (match 'sym ('sym 'quoted) (_ 'other)))
(t (match '(x) ((_) 'one) (_ 'other)))
(t (match (list 1 (list 2 3)) ((a (b c)) (list a b c))))
(t ((match-lambda ((a b) (+ a b)) (x x)) '(3 4)))
(t ((match-lambda* ((a b) (- a b)) (x x)) 9 4))
(t (match-let (((a b) '(1 2)) (#(c) #(3))) (list a b c)))
(t (catch 'match-error (lambda () (match 1 (2 'two))) (lambda (key . args) key)))
(t (match '(1 2) ((= car x) x)))
(t (match '(k . v) ((key . value) (list key value))))
(t (match '(1 2 3) ((a b ..1) (list a b)) (_ 'no)))
(t (match '(1 2) ((a b ..1) (list a b)) (_ 'no)))
(t (match '(1) ((a b ..1) (list a b)) (_ 'no)))
(t (match '((1 2) (3 4)) (((x y) ..1) (list x y)) (_ 'no)))
