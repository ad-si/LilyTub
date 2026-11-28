\version "2.26.0"
\include "pages.ily"

%% ly:one-page-breaking, and the one-line breakings with books that have
%% no scores.

\paper { page-breaking = #ly:one-page-breaking }

\case "one short page"
\book { \markup "Hello" \markup "World" }

\case "boxes"
\book { \markuplist \blks #40 #10 }

\case "boxes of different heights"
\book { \markup \blk #30 \markup \blk #50 \markup \blk #20 \markup \blk #70 \markup \blk #10 \markup \blk #40 }

\case "a low last line"
\book { \markup \blk #30 \markup \blk #1 }

\case "last-bottom-spacing"
\book {
  \paper { last-bottom-spacing = #'((basic-distance . 30) (minimum-distance . 40) (padding . 2)) }
  \markuplist \blks #5 #10
}

\case "last-bottom-spacing with exact numbers and padding only"
\book { \paper { last-bottom-spacing = #'((padding . 7/2)) } \markuplist \blks #5 #10 }

\case "no last-bottom-spacing"
\book { \paper { last-bottom-spacing = ##f } \markuplist \blks #5 #10 }

\case "titles, header and footer"
\book {
  \paper { oddHeaderMarkup = \markup \blk #7 oddFooterMarkup = \markup \blk #9 top-margin = 3 bottom-margin = 4 }
  \header { title = "Title" tagline = "Tagline" }
  \markuplist \blks #5 #10
}

\case "forced page breaks"
\book { \markuplist \blks #3 #10 \pageBreak \markuplist \blks #4 #10 }

\case "forbidden page breaks"
\book { \markuplist \blks #3 #10 \noPageBreak \markup \blk #5 \noPageBreak \markup \blk #6 \markuplist \blks #4 #10 }

\case "text"
\book { \markuplist { \wordwrap-lines { #(make-list 600 "lorem ipsum dolor") } } }

\case "book parts"
\book {
  \bookpart { \markuplist \blks #20 #10 }
  \bookpart { \markuplist \blks #30 #10 }
}

\case "one-line-breaking without scores"
\book { \paper { page-breaking = #ly:one-line-breaking left-margin = 3 right-margin = 4 } \markuplist \blks #5 #10 }

\case "one-line-auto-height-breaking without scores"
\book { \paper { page-breaking = #ly:one-line-auto-height-breaking top-margin = 3 bottom-margin = 4 } \markuplist \blks #5 #10 }
