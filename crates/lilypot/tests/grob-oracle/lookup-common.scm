;;; Shared by lookup.ly (LilyPond) and the unit tests of
;;; crates/lilypot/src/stencil.rs (LilyPot): how a shape drawn by one of
;;; the Lookup functions is reported, together with the arguments of the
;;; call that drew it.

;; Inexact numbers are rounded: the last digits depend on the compiler.
(define (lookup-rounded x)
  (cond ((pair? x) (cons (lookup-rounded (car x)) (lookup-rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))

;; One line: the function, its arguments, and the stencil it returned.
(define (lookup-report function arguments stencil)
  (write (list function arguments))
  (display " => ")
  (write (lookup-rounded (list (ly:stencil-expr stencil) (ly:stencil-extent stencil 0) (ly:stencil-extent stencil 1))))
  (newline))
