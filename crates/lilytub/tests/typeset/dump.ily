%% Typesets scores completely and prints the layout of the beams, of the
%% stems under them, of the rests, and of the tuplet brackets and numbers.
%%
%% The grobs are noted when they are processed after line breaking, and
%% printed by `\dump' when the book is done: put the scores in a \book
%% block and call \dump after it.  Asking for the layout from within a
%% stencil callback instead would ask for some of it too early.

#(define dump-grobs '())

#(define (dump-note grob)
  (set! dump-grobs (cons grob dump-grobs)))

#(define (dump-rounded x)
  (cond ((pair? x) (cons (dump-rounded (car x)) (dump-rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e4)) 1e4))
        ((ly:grob? x) 'grob)
        ((procedure? x) 'procedure)
        (else x)))

%% Where the event that caused the grob is in the input: line and column.
#(define (dump-where grob)
  (let* ((cause (ly:grob-property grob 'cause))
         (ev (cond ((ly:stream-event? cause) cause)
                   ((ly:grob? cause) (ly:grob-property cause 'cause))
                   (else #f)))
         (loc (and (ly:stream-event? ev) (ly:event-property ev 'origin))))
    (if (ly:input-location? loc)
        (let ((f (ly:input-file-line-char-column loc)))
          (format #f "~a:~a" (cadr f) (cadddr f)))
        "?")))

#(define (dump-props grob props)
  (map (lambda (p) (cons p (dump-rounded (ly:grob-property grob p)))) props))

#(define (dump-stencil grob)
  (let ((stencil (ly:grob-property grob 'stencil)))
    (if (ly:stencil? stencil)
        (list (dump-rounded (ly:stencil-extent stencil X)) (dump-rounded (ly:stencil-extent stencil Y)))
        stencil)))

#(define (dump-offset grob axis)
  (let ((parent (ly:grob-parent grob axis)))
    (if (ly:grob? parent) (dump-rounded (ly:grob-relative-coordinate grob parent axis)) parent)))

#(define (dump-grob grob)
  (cond
   ((not (pair? (ly:grob-basic-properties grob)))
    (format #t "dead\n"))
   ((grob::has-interface grob 'beam-interface)
    (format #t "Beam ~a ~s stencil ~s\n" (dump-where grob)
            (dump-props grob '(direction positions quantized-positions X-positions knee shorten concaveness least-squares-dy
                               beam-segments cross-staff))
            (dump-stencil grob))
    (let ((stems (ly:grob-object grob 'stems)))
      (for-each
       (lambda (stem)
         (format #t "  Stem ~a ~s\n" (dump-where stem)
                 (dump-props stem '(direction length stem-begin-position beaming))))
       (if (ly:grob-array? stems) (ly:grob-array->list stems) '()))))
   ((grob::has-interface grob 'tuplet-bracket-interface)
    (format #t "TupletBracket ~a ~s stencil ~s\n" (dump-where grob)
            (dump-props grob '(direction positions X-positions connect-to-neighbor cross-staff))
            (dump-stencil grob)))
   ((grob::has-interface grob 'tuplet-number-interface)
    (format #t "TupletNumber ~a ~s offsets ~s stencil ~s\n" (dump-where grob)
            (dump-props grob '(direction))
            (cons (dump-offset grob X) (dump-offset grob Y))
            (dump-stencil grob)))
   ((grob::has-interface grob 'rest-interface)
    (format #t "Rest ~a offset ~s\n" (dump-where grob) (dump-offset grob Y)))))

dump =
#(define-void-function () ()
  (for-each dump-grob (reverse dump-grobs))
  (set! dump-grobs '()))

\layout {
  \context {
    \Score
    \override Beam.after-line-breaking = #dump-note
    \override TupletBracket.after-line-breaking = #dump-note
    \override TupletNumber.after-line-breaking = #dump-note
    \override Rest.after-line-breaking = #dump-note
  }
}
