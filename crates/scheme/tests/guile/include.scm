;; include, include-from-path and add-to-load-path.  The test directory is
;; on the load path (-L).

(define (show x) (write x) (newline))

(define (try form)
  (catch #t
    (lambda () (eval form (current-module)))
    (lambda (key . args)
      (if (eq? key 'syntax-error)
          ;; (who message source-properties form subform), without the
          ;; file name, which depends on how the test is run.
          (list key (car args) (cadr args) (cadddr args))
          key))))

;; An absolute file name.  (A relative one is relative to the file the form
;; was read from, which Guile names relative to the -L directory.)
(define data (search-path %load-path "include-data.inc"))
(eval `(include ,data) (current-module))
(show (list included-a included-b))
(show (eval `(let () (include ,data) (* 10 included-b)) (current-module)))
(show (try `(include ,(string-append data ".missing"))))
(show (try '(include)))
(show (try '(include "a" "b")))

(include-from-path "include-data.inc")
(show included-b)
(show (try '(include-from-path "include-missing.inc")))

(define before (length %load-path))
(add-to-load-path "/nonexistent-include-dir")
(add-to-load-path "/nonexistent-include-dir")
(show (list (- (length %load-path) before) (car %load-path)))
