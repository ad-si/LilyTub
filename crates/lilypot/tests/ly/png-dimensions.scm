;;; ly:png-dimensions (lily/cairo.cc): the size of a PNG image, or #f
;;; with the warning cairo's status gives.

(define here (dirname (current-filename)))
(define (t . xs) (for-each (lambda (x) (write x) (display " ")) xs) (newline))
(define (try thunk) (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

(t (ly:png-dimensions (string-append here "/png/good.png")))
(for-each
 (lambda (name warning)
   (ly:expect-warning warning)
   (t name (ly:png-dimensions (string-append here "/png/" name))))
 '("missing.png" "short.png" "empty.png" "sig-only.png" "header-only.png" "trunc.png"
   "longtext.png" "badcrc.png" "badzlib.png" "zerowidth.png")
 '("error while reading PNG image: file not found" "error while reading PNG image: error while reading from input stream" "error while reading PNG image: error while reading from input stream" "error while reading PNG image: error while reading from input stream"
   "error while reading PNG image: error while reading from input stream" "error while reading PNG image: error while reading from input stream"
   "error while reading PNG image: error occurred in libpng" "error while reading PNG image: error occurred in libpng" "error while reading PNG image: error occurred in libpng" "error while reading PNG image: error occurred in libpng"))
(ly:check-expected-warnings)
(t (try (lambda () (ly:png-dimensions 'x))))
