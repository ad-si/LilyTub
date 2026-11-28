\version "2.26.0"

%% Oracle for the Lookup functions that no ly: procedure exposes: the
%% print callbacks of slurs, beams, staff lines and measure groupings are
%% wrapped so that the stencil they get from Lookup is printed together
%% with the arguments of the Lookup call.
%%
%% For Lookup::slur the arguments are known from the grob's properties.
%% For the other shapes they are recovered from the drawn expression,
%% which makes those lines a check of the remaining coordinates and of
%% the extent only.
%%
%% Record with ./record.sh; the unit tests of crates/lilypot/src/stencil.rs
%% call LilyPot's functions with the same arguments and compare.

%% record.sh runs LilyPond in this directory.
#(load (string-append (getcwd) "/lookup-common.scm"))

#(define (report-slur grob)
   (let* ((stencil (ly:slur::print grob))
          (staff-thick (ly:staff-symbol-line-thickness grob))
          (base-thick (* staff-thick (ly:grob-property grob 'thickness 1)))
          (line-thick (* staff-thick (ly:grob-property grob 'line-thickness 1))))
     (lookup-report 'slur
                    (list (ly:grob-property grob 'control-points)
                          (* (ly:grob-property grob 'direction) base-thick)
                          line-thick
                          (ly:grob-property grob 'dash-definition))
                    stencil)
     stencil))

%% Lookup::beam draws (polygon (x4 y4 x3 y3 x2 y2 x1 y1) blot #t) with
%% (x1 . y1) = (blot/2 . thick/2 - blot/2) and
%% (x3 . y3) = (width - blot/2 . width * slope - thick/2 + blot/2).
#(define (report-beam grob)
   (let* ((stencil (ly:beam::print grob))
          (offset (cons 0 0))
          ;; Beam::print moves the beam: (translate-stencil offset ...)
          (polygon (let unwrap ((expr (ly:stencil-expr stencil)))
                     (if (eq? (car expr) 'translate-stencil)
                         (begin
                           (set! offset (cons (+ (car offset) (car (cadr expr))) (+ (cdr offset) (cdr (cadr expr)))))
                           (unwrap (caddr expr)))
                         expr)))
          (points (cadr polygon))
          (blot (caddr polygon))
          (thick (* 2 (+ (list-ref points 7) (/ blot 2))))
          (width (+ (list-ref points 2) (/ blot 2)))
          (slope (/ (+ (list-ref points 3) (/ thick 2) (- (/ blot 2))) width))
          (moved-back (lambda (axis offset)
                        (let ((extent (ly:stencil-extent stencil axis)))
                          (cons (- (car extent) offset) (- (cdr extent) offset))))))
     (lookup-report 'beam (list slope width thick blot)
                    (ly:make-stencil polygon (moved-back 0 (car offset)) (moved-back 1 (cdr offset))))
     stencil))

%% Lookup::horizontal_line draws (draw-line thickness x1 0 x2 0).
#(define (report-staff-symbol grob)
   (let* ((stencil (ly:staff-symbol::print grob))
          (line (let find ((expr (ly:stencil-expr stencil)))
                  (cond ((not (pair? expr)) #f)
                        ((eq? (car expr) 'draw-line) expr)
                        (else (or (find (car expr)) (find (cdr expr)))))))
          (thickness (cadr line)))
     (lookup-report 'horizontal-line (list (cons (list-ref line 2) (list-ref line 4)) thickness)
                    (ly:make-stencil line (cons (list-ref line 2) (list-ref line 4)) (cons (- (/ thickness 2)) (/ thickness 2))))
     stencil))

\score {
  \relative {
    \override Staff.StaffSymbol.stencil = #report-staff-symbol
    \override Slur.stencil = #report-slur
    \override Beam.stencil = #report-beam
    \once \override Slur.control-points = #'((0 . 0) (1 . 2) (4 . 2) (5 . 0))
    c'4( d)
    \once \override Slur.control-points = #'((0 . 1) (1.5 . -1.25) (4 . -2) (6.5 . 0.5))
    \once \override Slur.direction = #DOWN
    \once \override Slur.thickness = 2.5
    c4( d)
    \once \override Slur.control-points = #'((0 . 0) (2 . 3) (6 . 3) (8 . 1))
    \slurDashed
    c4( d)
    \once \override Slur.control-points = #'((0 . 0) (2 . 3) (6 . 3) (8 . 1))
    \slurDashPattern #0.3 #0.5
    c4( d)
    \once \override Slur.control-points = #'((0 . 0) (2 . 3) (6 . 3) (8 . 1))
    \slurHalfDashed
    c4( d)
    \slurSolid
    \once \override Beam.positions = #'(2 . 2)
    c8[ d]
    \once \override Beam.positions = #'(2 . 3.5)
    c8[ d e f]
    \once \override Beam.positions = #'(3 . 1)
    c8[ d]
  }
}
