\version "2.26.0"
% -dprofile-property-accesses (lily/profile.cc): the grob object
% properties looked up while typesetting, with their counts.
#(ly:set-option 'profile-property-accesses #t)

\relative { c'8 d e f g4 a | \tuplet 3/2 { b8 c d } <c e>2 }

#(define (show what)
  (let ((alist (sort (hash-table->alist (ly:property-lookup-stats what))
                     (lambda (x y) (symbol<? (car x) (car y))))))
    (display (list what (length alist)))
    (newline)
    (for-each (lambda (e) (display e) (newline)) alist)))

#(define-public (show-all-stats book)
  (for-each show '(prob context grob)))

\layout { }
#(set! toplevel-book-handler
  (let ((handler toplevel-book-handler))
    (lambda (book)
      (handler book)
      (show-all-stats book))))
