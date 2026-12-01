;;; Which built-in bindings the core module (guile) has, and which only
;;; library modules export, so that a module sees them once it imports
;;; them.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

(define (bound? m s) (and (module-variable m s) #t))

(define core (resolve-module '(guile)))

(define library-only
  '(filter-map fold first lset-union match:substring regexp-substitute read-line
    make class-of <class> define-method pretty-print vector-map call/ec let/ec
    let-values receive cut and-let* match define-record-type bytevector-u8-ref
    get-u8 put-string open-input-pipe rassoc alist->hashq-table let-optional))

(define core-bindings
  '(map filter iota delete list-index call-with-input-string port-filename format
    make-regexp regexp-exec string-index string-join make-record-type
    call-with-values dynamic-wind with-fluids))

(t 'core-only (map (lambda (s) (bound? core s)) library-only))
(t 'core (map (lambda (s) (bound? core s)) core-bindings))
(t 'guile-user (map (lambda (s) (defined? s)) library-only))

;; Not Guile at all.
(t 'absent (map (lambda (s) (bound? core s))
                '(string-search-forward char->digit fluid-let procedure-arity hash-table-count
                  fresh-line root-module use-syntax exact-rational? string->uninterned-symbol)))

;; A module that uses (guile) sees the library bindings once it uses the
;; library module's interface.
(define m (make-module))
(module-use! m (resolve-interface '(guile)))
(t 'before (bound? m 'filter-map) (bound? m 'match:substring) (bound? m 'map))
(module-use! m (resolve-interface '(srfi srfi-1)))
(module-use! m (resolve-interface '(ice-9 regex)))
(t 'after (bound? m 'filter-map) (bound? m 'match:substring) (bound? m 'map))

;; Interfaces export the library bindings and the core bindings they
;; re-export, and nothing else.
(define srfi-1 (resolve-interface '(srfi srfi-1)))
(t 'srfi-1 (map (lambda (s) (bound? srfi-1 s)) '(fold filter-map map car delete string-index match:substring)))
(define goops (resolve-interface '(oop goops)))
(t 'goops (map (lambda (s) (bound? goops s)) '(make <class> class-of define-method fold)))

(use-modules ((srfi srfi-1) #:prefix s1:)
             ((ice-9 format) #:select ((format . f9)))
             ((ice-9 regex) #:select (match:substring string-match)))
(t 'prefix (defined? 's1:fold) (defined? 's1:map) (defined? 's1:car) (defined? 's1:string-index) (defined? 'fold))
(t 'select (defined? 'f9) (defined? 'match:substring) (defined? 'regexp-substitute))
(t (s1:fold + 0 '(1 2 3)) (f9 #f "~a" 1) (match:substring (string-match "b+" "abbc")))

(use-modules (srfi srfi-1) (ice-9 receive))
(t 'imported (fold cons '() '(1 2 3)) (receive (a b) (values 1 2) (list a b)))
