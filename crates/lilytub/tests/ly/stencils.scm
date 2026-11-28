;;; Stencils and the geometry helpers.  Uses nothing from the Scheme runtime.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline))

;; Inexact numbers are rounded to six decimals: the last digits depend on
;; whether the compiler fuses multiply-add (it does on arm64, not on x86-64).
(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))
(define (show s) (rounded (list (ly:stencil-expr s) (ly:stencil-extent s 0) (ly:stencil-extent s 1))))

;; The Scheme runtime registers these; do it here so the test also runs without it.
(for-each ly:register-stencil-expression '(draw-line round-filled-box polygon circle combine-stencil translate-stencil rotate-stencil scale-stencil with-outline))

(define box (ly:round-filled-box '(0 . 2) '(-1 . 1) 0.1))
(define line (ly:make-stencil '(draw-line 0.1 0 0 3 4) '(0 . 3) '(0 . 4)))
(define empty (ly:make-stencil '()))
(t (ly:stencil? box) (ly:stencil? 1) (show box) (show line) (show empty))
(t (ly:stencil-empty? box) (ly:stencil-empty? empty) (ly:stencil-empty? empty 0) (ly:stencil-empty? (ly:make-stencil '() '(0 . 1)) 0))
(t (show (ly:stencil-translate box '(1 . 2))) (show (ly:stencil-translate-axis box 3 0)) (show (ly:stencil-translate-axis box -1.5 1)))
(t (show (ly:stencil-add box line)) (show (ly:stencil-add)) (show (ly:stencil-add box)) (show (ly:stencil-add (ly:stencil-add box line) line)))
(t (show (ly:stencil-combine-at-edge box 0 1 line 0.5)) (show (ly:stencil-combine-at-edge box 1 -1 line)) (show (ly:stencil-combine-at-edge #f 0 1 line 1)))
(t (show (ly:stencil-combine-at-edge box 0 1 empty 0.5)) (show (ly:stencil-combine-at-edge empty 0 1 box 0.5)))
(t (show (ly:stencil-stack box 0 1 line 0.5)) (show (ly:stencil-stack box 1 1 line 0.2 3)) (show (ly:stencil-stack box 0 -1 line)))
(t (show (ly:stencil-aligned-to box 0 -1)) (show (ly:stencil-aligned-to box 0 1)) (show (ly:stencil-aligned-to line 1 0)) (show (ly:stencil-aligned-to empty 0 0)))
(t (show (ly:stencil-rotate box 90 0 0)) (show (ly:stencil-rotate-absolute line 180 0 0)) (show (ly:stencil-rotate box 45 -1 -1)))
(t (show (ly:stencil-scale box 2)) (show (ly:stencil-scale line 2 -1)) (show (ly:stencil-outline line box)))
(t (show (ly:bracket 1 '(0 . 4) 0.2 0.5)) (show (ly:bracket 0 '(-1 . 1) 0.1 -0.3)))
(t (show (ly:round-polygon '((0 . 0) (2 . 0) (2 . 1) (0 . 1)) 0.1)) (show (ly:round-polygon '((0 . 0) (2 . 0) (1 . 2)) 0.2 1.0 #f)))
(t (show (ly:round-polygon '((1 . 1)) 0.4)) (show (ly:round-polygon '((0 . 0) (3 . 4)) 0.2)) (show (ly:round-polygon '((0 . 0) (2 . 0) (2 . 2) (0 . 2)) 0.2 -1.0)))
(t (show (ly:round-filled-box '(0 . 1) '(0 . 0.05) 0.2)) (show (ly:round-filled-box '(2 . 1) '(0 . 1) 0.1)))
(t (ly:angle 1 1) (ly:angle '(0 . -2)) (ly:angle -1 0) (ly:angle 1 2) (ly:length 3 4) (ly:length '(1 . 1)))
(t (ly:directed 90) (ly:directed 45 2) (ly:directed '(3 . 4)) (ly:directed 180 '(2 . 3)) (ly:directed -30) (ly:directed 270) (ly:directed 720))
(define (try thunk) (catch #t thunk (lambda (key . args) key)))
(t (try (lambda () (ly:make-stencil '(unregistered-head 1)))) (try (lambda () (ly:stencil-extent box 2))) (try (lambda () (ly:stencil-add box 1))))

;; a box is empty on an axis only if its extent there is exactly (+inf.0 . -inf.0)
(let ((l '(draw-line 0.1 0 0 1 1)))
  (write (list (ly:stencil-empty? (ly:make-stencil l '(0 . 1) '(2 . 1)) 1)
               (ly:stencil-empty? (ly:make-stencil l '(0 . 1) '(2 . 1)))
               (ly:stencil-empty? (ly:make-stencil l '(0 . 1)))
               (ly:stencil-empty? empty-stencil)))
  (newline))
