\version "2.26.0"
\include "pages.ily"

%% ly:page-turn-breaking.  A top-level markup allows a page turn, but as
%% it has no line-break-permission, LilyPond reports a programming error
%% for it and does not turn the page there.  A book title that is given
%% all three permissions is a place for a page turn.

\paper { page-breaking = #ly:page-turn-breaking }

turnable = #'((is-title . #t) (page-turn-permission . allow) (page-break-permission . allow) (line-break-permission . allow))
forced = #'((is-title . #t) (page-turn-permission . force) (page-break-permission . force) (line-break-permission . allow))
unbreakable = #'((is-title . #t) (page-turn-permission . allow) (line-break-permission . allow))

\case "one short page"
\book { \markup "Hello" \markup "World" }

\case "boxes"
\book { \markuplist \blks #8 #40 }

\case "boxes, starting on a left page"
\book { \paper { first-page-number = 2 } \markuplist \blks #8 #40 }

\case "boxes, auto-first-page-number"
\book { \paper { auto-first-page-number = ##t } \markuplist \blks #8 #40 }

\case "three pages, auto-first-page-number"
\book { \paper { auto-first-page-number = ##t } \markuplist \blks #12 #40 }

\case "three pages, starting on a left page"
\book { \paper { first-page-number = 2 } \markuplist \blks #12 #40 }

\case "three pages, ragged-last-bottom off"
\book { \paper { ragged-last-bottom = ##f } \markuplist \blks #12 #40 }

\case "boxes of different heights, ragged-bottom"
\book {
  \paper { ragged-bottom = ##t }
  \markup \blk #30 \markup \blk #50 \markup \blk #20 \markup \blk #70 \markup \blk #10 \markup \blk #40
  \markup \blk #60 \markup \blk #5 \markup \blk #25 \markup \blk #45 \markup \blk #35 \markup \blk #15
}

\case "page turn commands"
\book { \markup \blk #40 \noPageTurn \markup \blk #40 \pageTurn \markup \blk #40 \allowPageTurn \markup \blk #40 }

\case "forced and forbidden page breaks"
\book { \markuplist \blks #2 #40 \pageBreak \markuplist \blks #2 #40 \noPageBreak \markup \blk #40 \noPageBreak \markup \blk #40 \markup \blk #40 }

\case "systems-per-page"
\book { \paper { systems-per-page = 2 } \markuplist \blks #8 #40 }

\case "min-systems-per-page"
\book { \paper { min-systems-per-page = 2 } \markuplist \blks #8 #40 }

\case "a box that is higher than the page"
\book { \markup \blk #20 \markup \blk #200 \markup \blk #20 }

\case "a book of page markers only"
\book { \label #'a \pageTurn }

\case "a title that allows a page turn"
\book { \paper { book-title-properties = #turnable } \header { title = "Title" } \markuplist \blks #2 #40 }

\case "a title that allows a page turn, before two pages"
\book { \paper { book-title-properties = #turnable } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "a title that allows a page turn, before three pages"
\book { \paper { book-title-properties = #turnable } \header { title = "Title" } \markuplist \blks #10 #40 }

\case "a title that allows a page turn, starting on a left page"
\book { \paper { book-title-properties = #turnable first-page-number = 2 } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "a title that allows a page turn, auto-first-page-number"
\book { \paper { book-title-properties = #turnable auto-first-page-number = ##t } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "a title that allows a page turn, cheap blank pages"
\book {
  \paper { book-title-properties = #turnable blank-page-penalty = 0 blank-last-page-penalty = 0 blank-after-score-page-penalty = 0 }
  \header { title = "Title" }
  \markuplist \blks #6 #40
}

\case "a title that allows a page turn, expensive blank pages"
\book {
  \paper { book-title-properties = #turnable blank-page-penalty = #1e7 blank-last-page-penalty = #1e7 ragged-last-bottom = ##f }
  \header { title = "Title" }
  \markuplist \blks #6 #40
}

\case "a title that forces a page turn"
\book { \paper { book-title-properties = #forced } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "a title that forces a page turn, starting on a left page"
\book { \paper { book-title-properties = #forced first-page-number = 2 } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "a title that allows a page turn but no page break"
\book { \paper { book-title-properties = #unbreakable } \header { title = "Title" } \markuplist \blks #6 #40 }

\case "book parts with titles that allow page turns"
\book {
  \paper { book-title-properties = #turnable }
  \bookpart { \header { title = "One" } \markuplist \blks #6 #40 }
  \bookpart { \header { title = "Two" } \markuplist \blks #3 #40 }
  \bookpart { \paper { auto-first-page-number = ##t } \header { title = "Three" } \markuplist \blks #5 #40 }
}
