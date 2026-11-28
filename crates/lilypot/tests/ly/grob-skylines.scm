;;; The skyline callbacks of grobs (lily/stencil-integral.cc): skylines
;;; from extents, from the stencil and from the elements.  See grobs.scm
;;; for how the grobs are made.

(define (t . xs)
  (for-each (lambda (x) (write x) (display " ")) xs)
  (newline)
  (force-output))

;; The key, message and arguments of an error; not the name of the
;; procedure, which GNU LilyPond derives from its C++ function names.
(define (try thunk)
  (catch #t thunk (lambda (key . args) (cons key (if (pair? args) (cdr args) args)))))

;; Runs (body make-grob-from-alist layout).
(define (with-grob-factory body)
  (if (defined? 'lilypot:make-grob)
      (let ((layout (ly:make-output-def)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (body (lambda (alist) (lilypot:make-grob alist layout)) layout))
      (let* ((done #f)
             (layout (ly:output-def-clone $defaultlayout))
             (eng (lambda (context)
                    (make-engraver
                     ((process-music engraver)
                      (if (not done)
                          (begin
                            (set! done #t)
                            (body (lambda (alist)
                                    (set-object-property! 'LilypotTestGrob 'translation-type? ly:grob-properties?)
                                    (set-object-property! 'LilypotTestGrob 'is-grob? #t)
                                    (ly:context-set-property! context 'LilypotTestGrob (ly:make-grob-properties alist))
                                    (ly:engraver-make-grob engraver 'LilypotTestGrob '()))
                                  layout)))))))
             (score-def (ly:output-def-lookup layout 'Score)))
        (ly:output-def-set-variable! layout 'line-thickness 0.1)
        (ly:output-def-set-variable! layout 'Score
                                     (ly:context-def-modify score-def (ly:make-context-mod `((consists ,eng)))))
        (ly:run-translator (make-music 'SkipEvent 'duration (ly:make-duration 2)) layout))))

;; Sloped roofs differ in the last digits depending on whether the
;; compiler fuses multiply-add, so points are shown to six decimals.
;; Adding 0.0 turns -0.0 into 0.0.
(define (round6 x) (if (or (inf? x) (nan? x)) x (+ 0.0 (/ (round (* x 1e6)) 1e6))))
(define (round-points points) (map (lambda (p) (cons (round6 (car p)) (round6 (cdr p)))) points))

;; Both skylines of a pair, as points along `axis'; anything else as is.
(define (sky pair axis)
  (if (and (pair? pair) (ly:skyline? (car pair)) (ly:skyline? (cdr pair)))
      (list (round-points (ly:skyline->points (car pair) axis)) (round-points (ly:skyline->points (cdr pair) axis)))
      pair))
(define (vsky pair) (sky pair X))
(define (hsky pair) (sky pair Y))

(define (skyline-tests make-grob-from-alist layout)
  (define made '())
  (define (make class name props)
    (let ((g (make-grob-from-alist
              (append props `((meta . ((name . ,name) (classes . (,class)) (interfaces . (grob-interface)))))))))
      (set! made (cons g made))
      g))
  (define (item name . props) (make 'Item name props))
  (define (spanner name . props) (make 'Spanner name props))

  (ly:set-option 'warning-as-error #t)

  ;; ---- skylines from extents ----
  (for-each
   (lambda (props)
     (let ((g (apply item 'Box props)))
       (t (vsky (ly:grob::simple-vertical-skylines-from-extents g))
          (hsky (ly:grob::simple-horizontal-skylines-from-extents g)))
       (t (vsky (ly:grob::pure-simple-vertical-skylines-from-extents g 0 10))
          (hsky (ly:grob::pure-simple-horizontal-skylines-from-extents g 0 10)))))
   `(((X-extent . (0 . 2)) (Y-extent . (-1 . 3)))
     ((X-extent . (-1.5 . 0.5)) (Y-extent . (0.25 . 0.75)) (cross-staff . #t))
     ((X-extent . (0 . 0)) (Y-extent . (0 . 0)))
     ((X-extent . (1 . 0)) (Y-extent . (-1 . 1)))
     ((X-extent . (0 . 2)) (Y-extent . (1 . -1)))
     ((X-extent . (0 . 2)) (Y-extent . (1 . -1)) (cross-staff . #t))
     ((X-extent . (0 . 2)) (Y-extent . (-1 . 1)) (X-offset . 3) (Y-offset . -2))
     ((X-extent . (0 . 2)) (Y-extent . (-1 . 1)) (cross-staff . 1))))

  ;; the pure range: beginnings and ends that are not column ranks
  (let ((g (item 'Box '(X-extent . (0 . 1))
                 `(Y-extent . ,(ly:make-unpure-pure-container
                                (lambda (g) '(-1 . 1))
                                (lambda (g beg end) (cons (- beg) end)))))))
    (for-each
     (lambda (range)
       (t range (vsky (ly:grob::pure-simple-vertical-skylines-from-extents g (car range) (cdr range)))
          (hsky (ly:grob::pure-simple-horizontal-skylines-from-extents g (car range) (cdr range)))))
     '((0 . 3) (2 . 5) (-1 . 4) (a . b) (1.5 . 2.5) (1 . -7))))

  ;; ---- skylines from the stencil ----
  (for-each
   (lambda (props)
     (let ((g (apply item 'Stencil props)))
       (t (vsky (ly:grob::vertical-skylines-from-stencil g))
          (hsky (ly:grob::horizontal-skylines-from-stencil g)))))
   `(((stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)))
     ((stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)) (skyline-horizontal-padding . 0.5) (skyline-vertical-padding . 0.25))
     ((stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)) (rotation . (90 0 0)))
     ((stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)) (rotation . (45 1 1)))
     ((stencil . ,(make-line-stencil 0.2 0 0 3 1)))
     ((stencil . ,(ly:make-stencil '(embedded-ps "x") '(0 . 1) '(0 . 2))))
     ((stencil . ,(ly:make-stencil '() '(0 . 1) '(0 . 2))))
     ((stencil . ,empty-stencil))
     ((stencil . #f))
     ()
     ((stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)) (skyline-horizontal-padding . pad))))

  ;; ---- skylines from the elements ----
  (let* ((parent (spanner 'Parent '(X-offset . 1) '(Y-offset . 2)))
         (a (item 'A '(X-offset . 3) '(Y-offset . -1)
                  `(vertical-skylines . ,(ly:skylines-for-stencil (ly:round-filled-box '(0 . 1) '(0 . 1) 0) X))
                  `(horizontal-skylines . ,(ly:skylines-for-stencil (ly:round-filled-box '(0 . 1) '(0 . 1) 0) Y))))
         (b (item 'B '(X-offset . -2) '(Y-offset . 4)
                  `(vertical-skylines . ,(ly:make-unpure-pure-container
                                          (lambda (g) (ly:skylines-for-stencil (ly:round-filled-box '(0 . 2) '(0 . 3) 0) X))
                                          (lambda (g beg end) (ly:skylines-for-stencil (ly:round-filled-box (cons 0 end) '(0 . 3) 0) X))))
                  `(horizontal-skylines . ,(ly:skylines-for-stencil (ly:round-filled-box '(0 . 2) '(0 . 3) 0) Y))))
         (c (item 'C '(vertical-skylines . #f) '(horizontal-skylines . 5)))
         (empty (spanner 'Empty)))
    (t (vsky (ly:grob::vertical-skylines-from-element-stencils empty))
       (hsky (ly:grob::horizontal-skylines-from-element-stencils empty)))
    (for-each (lambda (g) (ly:grob-set-parent! g X parent) (ly:grob-set-parent! g Y parent)
                      (ly:pointer-group-interface::add-grob parent 'elements g))
              (list a b c))
    (t (vsky (ly:grob::vertical-skylines-from-element-stencils parent))
       (hsky (ly:grob::horizontal-skylines-from-element-stencils parent)))
    (t (vsky (ly:grob::pure-vertical-skylines-from-element-stencils parent 0 5))
       (hsky (ly:grob::pure-horizontal-skylines-from-element-stencils parent 0 5)))
    (t (vsky (ly:grob::pure-vertical-skylines-from-element-stencils parent 1 'x)))
    ;; an element with its own parent: the common reference point
    (let ((d (item 'D '(X-offset . 0.5) '(Y-offset . 0.5)
                   `(vertical-skylines . ,(ly:skylines-for-stencil (ly:round-filled-box '(0 . 1) '(0 . 1) 0) X)))))
      (ly:grob-set-parent! d X a)
      (ly:grob-set-parent! d Y a)
      (ly:pointer-group-interface::add-grob parent 'elements d)
      (t (vsky (ly:grob::vertical-skylines-from-element-stencils parent)))
      (t (vsky (ly:grob::vertical-skylines-from-element-stencils a)))))

  ;; ---- errors ----
  (for-each
   (lambda (proc) (t (try (lambda () (proc 1)))))
   (list ly:grob::simple-vertical-skylines-from-extents ly:grob::simple-horizontal-skylines-from-extents
         ly:grob::vertical-skylines-from-stencil ly:grob::horizontal-skylines-from-stencil
         ly:grob::vertical-skylines-from-element-stencils ly:grob::horizontal-skylines-from-element-stencils))
  (for-each
   (lambda (proc) (t (try (lambda () (proc 'x 0 1)))))
   (list ly:grob::pure-simple-vertical-skylines-from-extents ly:grob::pure-simple-horizontal-skylines-from-extents
         ly:grob::pure-vertical-skylines-from-element-stencils ly:grob::pure-horizontal-skylines-from-element-stencils))
  (for-each
   (lambda (rotation)
     (let ((bad (item 'Bad `(stencil . ,(ly:round-filled-box '(0 . 2) '(-1 . 1) 0)) `(rotation . ,rotation))))
       (t (try (lambda () (ly:grob::vertical-skylines-from-stencil bad))))))
   '((30 . 1) (180) (90 x y)))

  (for-each ly:grob-suicide! made)
  (ly:check-expected-warnings)
  (ly:set-option 'warning-as-error #f))

(with-grob-factory skyline-tests)
