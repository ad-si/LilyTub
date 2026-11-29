;;; ly:png->eps-dump (lily/cairo.cc): a PNG image as EPS data for the PS
;;; backend.  The image data differs from cairo's, so only the EPS frame
;;; is compared.

(use-modules (rnrs bytevectors))
(define here (dirname (current-filename)))
(define (t . xs) (for-each (lambda (x) (write x) (display " ")) xs) (newline))
(define (try thunk) (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

(define (eps-lines name . color)
  (let* ((bv (call-with-output-bytevector
              (lambda (port)
                (apply ly:png->eps-dump (string-append here "/png/" name) port color))))
         (lines (string-split (utf8->string bv) #\newline)))
    (list (car lines)
          (find (lambda (l) (string-prefix? "%%BoundingBox:" l)) lines)
          (find (lambda (l) (string-prefix? "%%LanguageLevel:" l)) lines)
          (last (filter (lambda (l) (not (string-null? l))) lines)))))

(t (eps-lines "good.png" 1 1 1 1))
(t (eps-lines "rgba.png" 0.2 0.4 0.6 0.5))
(t (try (lambda () (ly:png->eps-dump 'x (current-output-port) 1 1 1 1))))
(t (try (lambda () (ly:png->eps-dump "x.png" 'port 1 1 1 1))))
(t (try (lambda () (ly:png->eps-dump "x.png" (current-output-port) 1 'g 1 1))))
(t (try (lambda () (ly:png->eps-dump "x.png" (current-output-port) 1 1 1 'a))))
