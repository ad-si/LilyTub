;; Forms Guile rejects at expansion time, where definitions are allowed,
;; module interface specifications and (ice-9 popen).

(use-modules (ice-9 popen) (ice-9 rdelim))

(define (try form)
  (catch 'syntax-error
    (lambda () (eval form (current-module)) 'ok)
    (lambda (key who message source form subform)
      (list key who message form subform))))

(define (show x) (write x) (newline))

;; Definitions in expression context.
(show (try '(if #t (define x 1))))
(show (try '(define (f) (if #t (define x 1)) 2)))
(show (try '(do ((i 0 (+ i 1))) ((= i 1)) (define x 6))))
(show (try '(define x (begin (define y 1) y))))
(show (try '(f (define x 1))))

;; Bodies, including those of when, unless, cond and case clauses.
(show (try '(lambda () (define x 1))))
(show (try '(let () (display 1) (define y 2))))
(show (try '(let* ((a 1)) (define x 1))))
(show (try '(let loop () (define x 1))))
(show (try '(let () (begin))))
(show (try '(when #t (define x 1))))
(show (try '(cond (#t (define x 1)))))
(show (let () (define x 1) (define (g) x) (g)))
(show (when #t (define x 2) x))
(show (unless #f (define x 3) x))
(show (cond (#f 0) (#t (define x 4) x)))
(show (cond (else (define x 5) x)))
(show (case 1 ((1) (define x 6) x)))
(show (case 2 ((1) 0) (else (define x 7) x)))
(begin (define top-level-in-begin 8))
(show top-level-in-begin)

;; _ is a syntactic keyword, unless bound.
(show (try '(_ 1)))
(show (try '(define (f) (list _))))
;; Which of several errors in a body is reported: the expressions after the
;; last definition are expanded from the last one backwards, then the forms
;; up to it in order.
(show (try '(lambda () (f (_ 1)) (f (_ 2)) 3)))
(show (try '(lambda () (f (_ 1)) (f (_ 2)) (f (_ 3)))))
(show (try '(lambda () (define x (_ 1)) (define y (_ 2)) 3)))
(show (try '(lambda () (define x (_ 1)) (f (_ 2)) 3)))
(show (try '(lambda () (f (_ 1)) (define x (_ 2)) (f (_ 3)) 4)))
(show (try '(lambda () (f (_ 1)) (define x 2) (define y (_ 3)) 4)))
(show (try '(let () (define-syntax m (syntax-rules () ((_) 1))) (f (_ 1)) (f (_ 2)))))
(show (try '(begin (f (_ 1)) (f (_ 2)))))
(show (let ((_ 9)) _))
(define (rest-args . _) _)
(show (rest-args 1 2))
(define-syntax second-of
  (syntax-rules ()
    ((_ _ b) b)))
(show (second-of 1 10))

;; Keywords used as expressions: the macro gets the bare identifier.
(show (try '(list if 1)))
(show (try '(list cond 1)))
(show (try '(list define 1)))
(show (try '(list begin 1)))
(show (try '(list lambda 1)))
(show (try '(list let 1)))
(show (try '(list set! 1)))
(show (try '(list quote 1)))
(show (try '(list syntax 1)))
(show (try '(list case-lambda 1)))
(show (try '(list define-public 1)))
(define-syntax pass (syntax-rules () ((_ x) x)))
(show (try '(list pass 1)))
(show (try '(let-syntax ((local (syntax-rules () ((_ x) x)))) (list local 1))))
(defmacro old-style (x) x)
(show (try '(list old-style 1)))
(define-syntax seven
  (lambda (x)
    (syntax-case x ()
      (id (identifier? #'id) #'7)
      ((_ a) #'a))))
(show (list seven (seven 8)))

;; Interface specifications.
(show (try '(use-modules ((srfi srfi-1) (ice-9 format)))))
(show (try '(define-module (test spec) #:use-module ((srfi srfi-1) (ice-9 format)))))
(use-modules ((srfi srfi-1) #:prefix s1:))
(show (s1:first '(11 12)))

;; Pipes.
(let* ((port (open-input-pipe "echo one; echo two; exit 3"))
       (first (read-line port))
       (second (read-line port)))
  (show (list first second (eof-object? (read-line port))))
  (show (status:exit-val (close-pipe port))))
(let ((port (open-pipe* OPEN_READ "printf" "%s-%s" "a" "b")))
  (show (read-line port))
  (show (status:exit-val (close-pipe port))))
(let ((port (open-output-pipe "cat > /dev/null")))
  (display "discarded\n" port)
  (show (status:exit-val (close-pipe port))))
(show (status:exit-val (close-pipe (open-input-pipe "exit 127"))))
