;;; ly:otf->cff (lily/otf-scheme.cc): the CFF table of an OpenType font.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

;; A checksum of a string of bytes.
(define (checksum s)
  (let loop ((i 0) (sum 0))
    (if (= i (string-length s))
        sum
        (loop (1+ i) (modulo (+ (* sum 31) (char->integer (string-ref s i))) 4294967291)))))

(define (show file . idx)
  (let ((cff (apply ly:otf->cff file idx)))
    (t (basename file) idx (string-length cff) (checksum cff)
       (map char->integer (string->list (substring cff 0 (min 8 (string-length cff))))))))

(for-each (lambda (name) (show (ly:find-file name)))
          '("emmentaler-11.otf" "emmentaler-20.otf" "emmentaler-26.otf"))
(show (ly:find-file "emmentaler-20.otf") 0)
(ly:expect-warning "font index must be non-negative, using index 0")
(show (ly:find-file "emmentaler-20.otf") -1)
(ly:expect-warning "font index 3 too large for font")
(show (ly:find-file "emmentaler-20.otf") 3)
(ly:check-expected-warnings)
(t (try (lambda () (ly:otf->cff 1))) (try (lambda () (ly:otf->cff "x.otf" 1.5))))
