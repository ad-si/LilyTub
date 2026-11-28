%% Prints every grob of the typeset score after page layout: where it is
%% relative to its system and how large it is.  Run with -dno-print-pages;
%% the same file works in GNU LilyPond, whose output is the reference.

#(define (dump-number x)
  (cond ((not (number? x)) x)
        ((or (inf? x) (nan? x)) x)
        (else (let ((r (/ (round (* x 1e4)) 1e4))) (if (zero? r) 0.0 r)))))

#(define (dump-interval i)
  (if (pair? i) (cons (dump-number (car i)) (dump-number (cdr i))) i))

#(define (dump-grob grob system)
  (let* ((meta (ly:grob-property grob 'meta))
         (name (assq-ref meta 'name))
         (stencil (ly:grob-property grob 'stencil)))
    (list name
          (dump-number (ly:grob-relative-coordinate grob system X))
          (dump-number (ly:grob-relative-coordinate grob system Y))
          (dump-interval (ly:grob-extent grob system X))
          (dump-interval (ly:grob-extent grob system Y))
          (if (ly:stencil? stencil)
              (list (dump-interval (ly:stencil-extent stencil X))
                    (dump-interval (ly:stencil-extent stencil Y)))
              #f))))

#(define (dump-less a b)
  (let ((sa (object->string a)) (sb (object->string b)))
    (string<? sa sb)))

#(define (dump-system line)
  (let ((system (ly:prob-property line 'system-grob)))
    (if (ly:grob? system)
        (let* ((elements (ly:grob-array->list (ly:grob-object system 'all-elements)))
               (rows (sort (map (lambda (g) (dump-grob g system)) elements) dump-less)))
          (format #t "system ~a: ~a grobs, extent ~s ~s\n"
                  (ly:grob-property system 'rank-on-page #f)
                  (length rows)
                  (dump-interval (ly:grob-extent system system X))
                  (dump-interval (ly:grob-extent system system Y)))
          (for-each (lambda (row) (format #t "  ~s\n" row)) rows))
        (format #t "title/markup: ~s\n"
                (let ((stencil (ly:prob-property line 'stencil)))
                  (list (dump-interval (ly:stencil-extent stencil X))
                        (dump-interval (ly:stencil-extent stencil Y))))))))

#(define (dump-pages layout pages)
  (for-each
   (lambda (page)
     (format #t "page ~a\n" (ly:prob-property page 'page-number))
     (for-each
      (lambda (line offset)
        (format #t " at ~s\n" (dump-number offset))
        (dump-system line))
      (ly:prob-property page 'lines)
      (ly:prob-property page 'configuration)))
   pages))

\paper {
  #(define page-post-process dump-pages)
  tagline = ##f
}
