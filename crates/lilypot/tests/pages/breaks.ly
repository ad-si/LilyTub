\version "2.26.0"
\include "pages.ily"

%% Break permissions, compressed lines, book parts, labels, and the
%% settings that count the systems of a page.

#(set! show-lines #t)

\case "forced page breaks"
\book { \markuplist \blks #3 #10 \pageBreak \markuplist \blks #4 #10 \pageBreak \pageBreak \markup \blk #10 }

\case "a forced break and page-count 2"
\book { \paper { page-count = 2 } \markuplist \blks #3 #10 \pageBreak \markuplist \blks #4 #10 }

\case "a forced break and page-count 3"
\book { \paper { page-count = 3 } \markuplist \blks #3 #10 \pageBreak \markuplist \blks #4 #10 }

\case "two forced breaks and page-count 2"
\book { \paper { page-count = 2 } \markup \blk #10 \pageBreak \markup \blk #10 \pageBreak \markup \blk #10 }

\case "forbidden page breaks"
\book { \markuplist \blks #2 #10 \noPageBreak \markup \blk #10 \noPageBreak \markup \blk #12 \noPageBreak \markup \blk #14 \markuplist \blks #2 #10 }

\case "forbidden page breaks where the page would break"
\book {
  \paper { ragged-last-bottom = ##f }
  \markuplist \blks #13 #10 \noPageBreak \markup \blk #11 \noPageBreak \markup \blk #12 \noPageBreak \markup \blk #13 \markuplist \blks #12 #10
}

\case "all page breaks forbidden"
\book {
  \markup \blk #40 \noPageBreak \markup \blk #40 \noPageBreak \markup \blk #40 \noPageBreak \markup \blk #40 \noPageBreak \markup \blk #40
}

\case "paragraphs"
\book {
  \paper { paper-height = 80 }
  \markuplist { \wordwrap-lines { #(make-list 60 "lorem ipsum dolor") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "sit amet consectetur") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "adipiscing elit sed do") } }
}

\case "paragraphs without orphan-penalty"
\book {
  \paper { paper-height = 80 orphan-penalty = 0 }
  \markuplist { \wordwrap-lines { #(make-list 60 "lorem ipsum dolor") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "sit amet consectetur") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "adipiscing elit sed do") } }
}

\case "paragraphs, page-count 3"
\book {
  \paper { paper-height = 80 page-count = 3 orphan-penalty = 5 }
  \markuplist { \wordwrap-lines { #(make-list 60 "lorem ipsum dolor") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "sit amet consectetur") } }
  \markuplist { \wordwrap-lines { #(make-list 60 "adipiscing elit sed do") } }
}

\case "labels"
\book {
  \label #'start
  \markuplist \blks #10 #10
  \label #'a \label #'b
  \markuplist \blks #20 #10
  \label #'c
  \markup \blk #10
}

#(set! show-lines #f)

\case "book parts"
\book {
  \header { title = "Book" }
  \markup \blk #10
  \bookpart { \header { subtitle = "Part 1" } \label #'one \markuplist \blks #20 #10 }
  \bookpart { \paper { ragged-last-bottom = ##f } \header { subtitle = "Part 2" } \label #'two \markuplist \blks #20 #10 }
  \bookpart { \label #'three \markuplist \blks #3 #10 }
}

\case "book parts with their own page numbers"
\book {
  \paper { bookpart-level-page-numbering = ##t }
  \bookpart { \label #'one \markuplist \blks #20 #10 }
  \bookpart { \paper { first-page-number = 10 } \label #'two \markuplist \blks #20 #10 }
}

\case "systems-per-page"
\book { \paper { systems-per-page = 3 } \markuplist \blks #20 #10 }

\case "systems-per-page and forced breaks"
\book { \paper { systems-per-page = 3 } \markuplist \blks #5 #10 \pageBreak \markuplist \blks #5 #10 \pageBreak \markuplist \blks #5 #10 }

\case "systems-per-page and page-count"
\book { \paper { systems-per-page = 3 page-count = 2 } \markuplist \blks #5 #10 \pageBreak \markuplist \blks #5 #10 }

\case "systems-per-page with min-systems-per-page"
\book { \paper { systems-per-page = 3 min-systems-per-page = 2 } \markuplist \blks #20 #10 }

\case "min-systems-per-page larger than max-systems-per-page"
\book { \paper { min-systems-per-page = 5 max-systems-per-page = 2 } \markuplist \blks #20 #10 }

\case "min-systems-per-page"
\book { \paper { min-systems-per-page = 2 } \markuplist \blks #40 #10 }

\case "min-systems-per-page and page-count 2"
\book { \paper { min-systems-per-page = 2 page-count = 2 } \markuplist \blks #20 #10 }

\case "min-systems-per-page and page-count 3"
\book { \paper { min-systems-per-page = 2 page-count = 3 } \markuplist \blks #40 #10 }

\case "max-systems-per-page"
\book { \paper { max-systems-per-page = 2 } \markuplist \blks #40 #10 }

\case "a book title that counts as a system"
\book {
  \paper { book-title-properties = #'() max-systems-per-page = 1 }
  \header { title = "Title" }
  \markuplist \blks #40 #10
}

\case "titles that count as systems, with systems-per-page"
\book {
  \paper { book-title-properties = #'() systems-per-page = 1 }
  \bookpart { \header { title = "One" } \markuplist \blks #20 #10 }
  \bookpart { \header { title = "Two" } \markuplist \blks #3 #10 }
}

\case "titles that count as systems, with min-systems-per-page"
\book {
  \paper { book-title-properties = #'() min-systems-per-page = 2 }
  \bookpart { \header { title = "One" } \markuplist \blks #20 #10 }
  \bookpart { \paper { page-count = 2 } \header { title = "Two" } \markuplist \blks #20 #10 }
  \bookpart { \paper { page-count = 3 } \header { title = "Three" } \markuplist \blks #20 #10 }
}

\case "a book of page markers only"
\book { \label #'a \pageBreak }

\case "a book of an empty markup list"
\book { \markuplist { } }

\case "a book of an empty markup list, page-count 2"
\book { \paper { page-count = 2 } \markuplist { } }
