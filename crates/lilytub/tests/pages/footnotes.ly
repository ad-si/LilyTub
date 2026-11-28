\version "2.26.0"
\include "pages.ily"

%% Footnotes of top-level markups: their numbers, their stencils, and the
%% room they take at the bottom of the page.

#(set! show-lines #t)

#(define (show-footnote-table paper pages)
  (show-pages paper pages)
  (for-each
   (lambda (entry)
     (format #t "  footnote ~a: ~a ~a\n"
             (if (symbol? (car entry)) 'symbol (car entry))
             (if (ly:stencil? (cdr entry)) (rounded (ly:stencil-extent (cdr entry) X)) (cdr entry))
             (stencil-height (cdr entry))))
   (ly:output-def-lookup paper 'number-footnote-table '())))

\paper { page-post-process = #show-footnote-table }

\case "a footnote"
\book { \markup { a \footnote b c } \markup \blk #10 }

\case "numbered footnotes"
\book {
  \markup { a \auto-footnote b c }
  \markup \blk #10
  \markup { d \auto-footnote e \column { f g h } i \auto-footnote j k \footnote l m }
}

\case "footnotes on several pages"
\book {
  \markup { \blk #20 \auto-footnote a \blk #3 }
  \markup { \blk #20 \auto-footnote b \blk #3 }
  \markup { \blk #20 \auto-footnote c \blk #3 }
  \markup { \blk #20 \auto-footnote d \blk #3 }
  \markup { \blk #20 \auto-footnote e \blk #3 }
  \markup { \blk #20 \auto-footnote f \blk #3 }
  \markup { \blk #20 \auto-footnote g \blk #3 }
  \markup { \blk #20 \auto-footnote h \blk #3 }
  \markup { \blk #20 \auto-footnote i \blk #3 }
  \markup { \blk #20 \auto-footnote j \blk #3 }
  \markup { \blk #20 \auto-footnote k \blk #3 }
  \markup { \blk #20 \auto-footnote l \blk #3 }
}

\case "footnotes on several pages, numbers starting anew"
\book {
  \paper { reset-footnotes-on-new-page = ##t }
  \markup { \blk #20 \auto-footnote a \blk #3 }
  \markup { \blk #20 \auto-footnote b \blk #3 }
  \markup { \blk #20 \auto-footnote c \blk #3 }
  \markup { \blk #20 \auto-footnote d \blk #3 }
  \markup { \blk #20 \auto-footnote e \blk #3 }
  \markup { \blk #20 \auto-footnote f \blk #3 }
  \markup { \blk #20 \auto-footnote g \blk #3 }
  \markup { \blk #20 \auto-footnote h \blk #3 }
  \markup { \blk #20 \auto-footnote i \blk #3 }
  \markup { \blk #20 \auto-footnote j \blk #3 }
  \markup { \blk #20 \auto-footnote k \blk #3 }
  \markup { \blk #20 \auto-footnote l \blk #3 }
}

\case "high footnotes"
\book {
  \paper { ragged-last-bottom = ##f }
  \markup { \blk #30 \footnote a \blk #20 }
  \markup { \blk #30 \footnote b \blk #25 }
  \markup { \blk #30 \auto-footnote c \blk #30 }
  \markup { \blk #30 \footnote d \blk #35 \footnote e \blk #5 }
  \markup { \blk #30 }
}

\case "footnote settings"
\book {
  \paper {
    footnote-separator-markup = \markup \blk #2
    footnote-padding = 1.5
    footnote-footer-padding = 2.5
    footnote-number-raise = 1.25
    footnote-numbering-function = #(lambda (n) (make-bold-markup (number->string (* 10 (1+ n)))))
  }
  \markup { \blk #30 \auto-footnote a \blk #20 }
  \markup { \blk #30 \auto-footnote b \blk #25 }
  \markup { \blk #30 \auto-footnote c \blk #30 }
  \markup { \blk #30 \footnote d \blk #35 \auto-footnote e \blk #5 }
  \markup { \blk #30 }
}

\case "no footnote separator"
\book {
  \paper { footnote-separator-markup = ##f }
  \markup { \blk #30 \auto-footnote a \blk #20 }
  \markup { \blk #30 \auto-footnote b \blk #25 }
}

\case "footnotes with forbidden page breaks, minimal breaking"
\book {
  \paper { page-breaking = #ly:minimal-breaking }
  \markup { \blk #30 \auto-footnote a \blk #20 } \noPageBreak
  \markup { \blk #30 \auto-footnote b \blk #25 } \noPageBreak
  \markup { \blk #30 \auto-footnote c \blk #30 }
  \markup { \blk #30 \footnote d \blk #35 \auto-footnote e \blk #5 }
  \markup { \blk #30 }
}

\case "footnotes, page-count 3"
\book {
  \paper { page-count = 3 }
  \markup { \blk #30 \auto-footnote a \blk #20 }
  \markup { \blk #30 \auto-footnote b \blk #25 }
  \markup { \blk #30 \auto-footnote c \blk #30 }
  \markup { \blk #30 \footnote d \blk #35 \auto-footnote e \blk #5 }
  \markup { \blk #30 }
}

\case "footnotes in book parts"
\book {
  \bookpart { \markup { a \auto-footnote b c } }
  \bookpart { \markup { d \auto-footnote e f \auto-footnote g h } }
}
