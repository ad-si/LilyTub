;;; Ledger lines of note heads in two neighbouring columns: where they would
;;; get too close, Ledger_line_spanner::print shortens them.
;;;
;;; Loaded by ledger-lines.ly, where a Scheme engraver calls ledger-lines-report
;;; with the two columns of the first time step of a real score (LilyPond),
;;; and by the unit test of crates/lilytub/src/layout/ledger_line_spanner.rs,
;;; which makes two columns with the same ranks by hand (LilyTub).  Both
;;; print the same report.

;; Inexact numbers are rounded: the last digits depend on the compiler.
(define (ledger-lines-rounded x)
  (cond ((pair? x) (cons (ledger-lines-rounded (car x)) (ledger-lines-rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))

;; make-grob takes the name of a grob.  `left` and `right` are paper columns
;; with consecutive ranks and the same X parent.  A scenario is a distance
;; between the columns, the heads of each column, and properties of the
;; spanner; a head is a staff position, or a staff position with an X offset.
(define (ledger-lines-report make-grob left right)
  (define made '())
  (define (make name . props)
    (let ((g (make-grob name)))
      (set! made (cons g made))
      (for-each (lambda (p) (ly:grob-set-property! g (car p) (cdr p))) props)
      g))
  (define font (ly:system-font-load "emmentaler-20"))
  (define group (make 'VerticalAxisGroup))
  (define system (ly:grob-parent left 0))
  (define position 0)
  (define (scenario label distance left-heads right-heads . props)
    (let ((spanner (apply make 'LedgerLineSpanner props))
          (staff (make 'StaffSymbol)))
      (ly:grob-set-parent! staff 1 group)
      (ly:grob-set-parent! spanner 0 system)
      (ly:grob-set-object! spanner 'staff-symbol staff)
      ;; the columns are moved from scenario to scenario
      (ly:grob-translate-axis! right (- distance position) 0)
      (set! position distance)
      (for-each
       (lambda (paper-column heads)
         (let ((column (make 'NoteColumn '(X-extent . #f))))
           (ly:grob-set-parent! column 0 paper-column)
           (for-each
            (lambda (spec)
              (let ((head (make 'NoteHead (cons 'staff-position (if (pair? spec) (car spec) spec))
                                (cons 'X-offset (if (pair? spec) (cdr spec) 0))
                                (cons 'stencil (ly:font-get-glyph font "noteheads.s2")))))
                (ly:grob-set-object! head 'staff-symbol staff)
                (ly:grob-set-parent! head 0 column)
                (ly:grob-set-parent! head 1 group)
                (ly:pointer-group-interface::add-grob spanner 'note-heads head)))
            heads)))
       (list left right) (list left-heads right-heads))
      (let ((s (ly:ledger-line-spanner::print spanner)))
        (write label)
        (display " ")
        (write (if (ly:stencil? s) (ledger-lines-rounded (list (ly:stencil-expr s) (ly:stencil-extent s 0))) s))
        (newline))))
  (scenario 'far 10 '(8) '(8))
  (scenario 'close 3 '(8) '(8))
  (scenario 'touching 2.3 '(8) '(8))
  (scenario 'first-line 3 '(6) '(6))
  (scenario 'first-space 3 '(5) '(8))
  (scenario 'first-space-right 3 '(9) '(5))
  (scenario 'in-staff 3 '(4) '(8))
  (scenario 'below 3 '(-8) '(-9))
  (scenario 'first-line-below 3 '(-6) '(-11))
  (scenario 'opposite 3 '(8) '(-8))
  (scenario 'chords 3 '(6 8 -7) '(7 -6 -10))
  (scenario 'chord-and-second 3 '(8 (9 . 1.1)) '(10))
  (scenario 'gap 3 '(8) '(8) '(gap . 0.5))
  (scenario 'no-gap 3 '(8) '(8) '(gap . 0))
  (scenario 'length-fraction 3 '(8) '(8) '(length-fraction . 0.5))
  (scenario 'short 3 '(8) '(8) '(length-fraction . 0.1))
  (scenario 'overlapping 1 '(8) '(8))
  (scenario 'only-left 3 '(8 -8) '())
  (scenario 'only-right 3 '() '(7))
  (for-each ly:grob-suicide! made))
