;;; Property settings whose effect on a grob's printed stencil is compared
;;; between LilyPond and LilyTub: (name . ((property . value) ...)).
;;; Loaded by print-stencil.ly (LilyPond) and by the unit tests of
;;; crates/lilytub/src/grob (LilyTub).

(define print-stencil-base (ly:make-stencil '(circle 1 0.1 #t) '(-1 . 1) '(-1 . 1)))

(define print-stencil-cases
  `((plain)
    (color-name (color . "red"))
    (color-css (color . "#12abEF"))
    (color-rgb (color . (0.5 0.25 1)))
    (color-rgba (color . (0 1/2 1.0 0.25)))
    (rotation (rotation . (90 0 0)))
    (rotation-off-centre (rotation . (45 -1 1)))
    (attributes (output-attributes . ((id . 123) (class . "foo"))))
    (whiteout (whiteout . #t))
    (whiteout-number (whiteout . 3))
    (whiteout-rounded (whiteout . #t) (whiteout-style . rounded-box))
    (whiteout-color (whiteout . #t) (whiteout-color . "blue"))
    (whiteout-color-list (whiteout . #t) (whiteout-color . (1 0 0)))
    (whiteout-bad-color (whiteout . #t) (whiteout-color . 5))
    (whiteout-false (whiteout . #f) (whiteout-color . "blue"))
    (everything (color . "green") (rotation . (30 1 0)) (whiteout . 1.5) (whiteout-style . box)
                (output-attributes . ((id . "x"))))
    (callbacks (color . ,(lambda (grob) "red")) (rotation . ,(lambda (grob) '(180 0 0))))))

;; Inexact numbers are rounded: the last digits depend on the compiler.
(define (print-stencil-rounded x)
  (cond ((pair? x) (cons (print-stencil-rounded (car x)) (print-stencil-rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))
