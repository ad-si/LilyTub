\version "2.26.0"
\include "pages.ily"

%% ly:optimal-breaking with books of titles and markups only.

\case "one short page"
\book { \markup "Hello" \markup "World" }

\case "text over two pages"
\book { \markup "Hello" \markup "World" \markuplist { \wordwrap-lines { #(make-list 400 "lorem ipsum dolor") } } }

\case "boxes over three pages"
\book { \markuplist \blks #40 #10 }

\case "boxes of different heights"
\book {
  \markup \blk #30 \markup \blk #50 \markup \blk #20 \markup \blk #70 \markup \blk #10 \markup \blk #40
  \markup \blk #60 \markup \blk #5 \markup \blk #25 \markup \blk #45 \markup \blk #35 \markup \blk #15
}

\case "ragged-bottom"
\book { \paper { ragged-bottom = ##t } \markuplist \blks #40 #10 }

\case "ragged-last-bottom off"
\book { \paper { ragged-last-bottom = ##f } \markuplist \blks #40 #10 }

\case "ragged-bottom and not ragged-last-bottom"
\book { \paper { ragged-bottom = ##t ragged-last-bottom = ##f } \markuplist \blks #25 #10 }

\case "a single page that is not ragged"
\book { \paper { ragged-last-bottom = ##f } \markuplist \blks #5 #10 }

\case "page-count 1 too few"
\book { \paper { page-count = 1 } \markuplist \blks #40 #10 }

\case "page-count 2 too few"
\book { \paper { page-count = 2 } \markuplist \blks #40 #10 }

\case "page-count 3"
\book { \paper { page-count = 3 } \markuplist \blks #40 #10 }

\case "page-count 5"
\book { \paper { page-count = 5 } \markuplist \blks #40 #10 }

\case "page-count 2 of a short book"
\book { \paper { page-count = 2 } \markuplist \blks #6 #10 }

\case "page-count 1 of a short book"
\book { \paper { page-count = 1 } \markuplist \blks #6 #10 }

\case "page-count larger than the number of lines"
\book { \paper { page-count = 4 } \markuplist \blks #3 #10 }

\case "page-count 0"
\book { \paper { page-count = 0 } \markuplist \blks #20 #10 }

\case "page-count that is not an integer"
\book { \paper { page-count = 2.5 } \markuplist \blks #20 #10 }

\case "first-page-number"
\book { \paper { first-page-number = 7 } \markuplist \blks #40 #10 }

\case "page-spacing-weight"
\book { \paper { page-spacing-weight = 1 ragged-last-bottom = ##f } \markuplist \blks #33 #10 }

\case "a box that is higher than the page"
\book { \markup \blk #20 \markup \blk #200 \markup \blk #20 }

\case "only a box that is higher than the page"
\book { \markup \blk #200 }

\case "spacing variables"
\book {
  \paper {
    top-markup-spacing = #'((basic-distance . 5) (minimum-distance . 4) (padding . 3) (stretchability . 2))
    markup-markup-spacing = #'((basic-distance . 6) (minimum-distance . 2) (padding . 1.5) (stretchability . 20))
    last-bottom-spacing = #'((basic-distance . 3) (minimum-distance . 2) (padding . 4) (stretchability . 10))
    ragged-last-bottom = ##f
  }
  \markuplist \blks #40 #10
}

\case "spacing variables that are not alists"
\book {
  \paper { top-markup-spacing = #'() markup-markup-spacing = ##f last-bottom-spacing = #'((padding . x) (basic-distance . 2)) }
  \markuplist \blks #20 #10
}

\case "no header and footer"
\book {
  \paper { oddHeaderMarkup = ##f evenHeaderMarkup = ##f oddFooterMarkup = ##f evenFooterMarkup = ##f }
  \markuplist \blks #40 #10
}

\case "high headers and footers"
\book {
  \paper {
    oddHeaderMarkup = \markup \blk #20
    evenHeaderMarkup = \markup \blk #5
    oddFooterMarkup = \markup \blk #15
    evenFooterMarkup = \markup \blk #40
  }
  \markuplist \blks #40 #10
}

\case "a small page"
\book { \paper { paper-height = 60 top-margin = 2 bottom-margin = 3 } \markuplist \blks #12 #10 }

\case "titles"
\book {
  \header { title = "Title" subtitle = "Subtitle" composer = "Composer" tagline = "Tagline" }
  \markuplist \blks #30 #10
}

\case "an empty book"
\book { \header { dedication = "x" } }

\case "a book with a header that makes a title only"
\book { \header { title = "Title" } }
