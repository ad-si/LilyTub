\version "2.26.0"
\include "pages.ily"

%% ly:minimal-breaking: as many lines on each page as fit.

\paper { page-breaking = #ly:minimal-breaking }

\case "one short page"
\book { \markup "Hello" \markup "World" }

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

\case "forced page breaks"
\book { \markuplist \blks #3 #10 \pageBreak \markuplist \blks #20 #10 \pageBreak \pageBreak \markup \blk #10 }

\case "forbidden page breaks"
\book { \markuplist \blks #14 #10 \noPageBreak \markup \blk #10 \noPageBreak \markup \blk #10 \noPageBreak \markup \blk #10 \markuplist \blks #20 #10 }

\case "a box that is higher than the page"
\book { \markup \blk #20 \markup \blk #200 \markup \blk #20 }

\case "the last line does not fit under the tagline"
\book {
  \paper { oddFooterMarkup = \markup \if \on-last-page \blk #30 evenFooterMarkup = \markup \if \on-last-page \blk #30 }
  \markuplist \blks #15 #10
}

\case "the last line of several does not fit under the tagline"
\book {
  \paper { oddFooterMarkup = \markup \if \on-last-page \blk #30 evenFooterMarkup = \markup \if \on-last-page \blk #30 }
  \markuplist \blks #30 #10
}

\case "first-page-number and high headers"
\book {
  \paper { first-page-number = 4 oddHeaderMarkup = \markup \blk #20 evenHeaderMarkup = \markup \blk #5 }
  \markuplist \blks #40 #10
}

\case "text"
\book { \markuplist { \wordwrap-lines { #(make-list 600 "lorem ipsum dolor") } } }
