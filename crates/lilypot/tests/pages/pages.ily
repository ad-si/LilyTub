%% Shared by the page layout tests: prints what page breaking and page
%% layout produce for each book (part), through the page-post-process
%% hook of the \paper block.  Nothing is written to files.

#(ly:set-option 'print-pages #f)

#(define (rounded x)
  (cond ((pair? x) (cons (rounded (car x)) (rounded (cdr x))))
        ((and (number? x) (inexact? x) (not (inf? x)) (not (nan? x))) (/ (round (* x 1e6)) 1e6))
        (else x)))

#(define (stencil-height s)
  (if (ly:stencil? s)
      (if (ly:stencil-empty? s) 'empty (rounded (ly:stencil-extent s Y)))
      s))

#(define (show-line line)
  (format #t "    line: title ~a tight ~a height ~a footnotes ~a break ~a turn ~a labels ~a\n"
          (ly:prob-property line 'is-title #f)
          (ly:prob-property line 'tight-spacing #f)
          (stencil-height (ly:prob-property line 'stencil))
          (stencil-height (ly:prob-property line 'footnote-stencil))
          (ly:prob-property line 'page-break-permission)
          (ly:prob-property line 'page-turn-permission)
          (ly:prob-property line 'labels)))

#(define show-lines #f)

#(define (show-pages paper pages)
  (format #t "  ~a page(s)\n" (length pages))
  (for-each
   (lambda (page)
     (format #t "  page ~a: ~a line(s), last ~a/~a, head ~a, foot ~a, height ~a, bottom-edge ~a\n   configuration ~a\n"
             (ly:prob-property page 'page-number)
             (length (ly:prob-property page 'lines))
             (ly:prob-property page 'is-bookpart-last-page)
             (ly:prob-property page 'is-last-bookpart)
             (stencil-height (ly:prob-property page 'head-stencil))
             (stencil-height (ly:prob-property page 'foot-stencil))
             (rounded (ly:prob-property page 'paper-height))
             (rounded (ly:prob-property page 'bottom-edge))
             (rounded (ly:prob-property page 'configuration)))
     (if show-lines (for-each show-line (ly:prob-property page 'lines))))
   pages)
  (format #t "  paper: height ~a width ~a first-page-number ~a\n"
          (rounded (ly:output-def-lookup paper 'paper-height))
          (rounded (ly:output-def-lookup paper 'paper-width))
          (ly:output-def-lookup paper 'first-page-number))
  (format #t "  labels ~a\n  absolute ~a\n  strings ~a\n  counter ~a, footnote table of ~a\n"
          (ly:output-def-lookup paper 'label-page-table)
          (ly:output-def-lookup paper 'label-absolute-page-table)
          (ly:output-def-lookup paper 'label-page-string-table)
          (ly:output-def-lookup paper 'absolute-page-counter)
          (length (ly:output-def-lookup paper 'number-footnote-table '()))))

%% A black box, H staff spaces high: its size does not depend on fonts.
#(define-markup-command (blk layout props h) (number?)
  (make-filled-box-stencil '(0 . 10) (cons 0 h)))

%% N boxes, each a top-level markup of its own.
#(define-markup-list-command (blks layout props n h) (index? number?)
  (map (lambda (i) (make-filled-box-stencil '(0 . 10) (cons 0 h))) (iota n)))

case =
#(define-void-function (name) (string?)
  (format #t "== ~a\n" name))

\paper {
  page-post-process = #show-pages
}
