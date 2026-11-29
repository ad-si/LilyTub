% A backslash before a newline: in the music modes the lexer's {SHORTHAND}
% rule `.` takes it as the shorthand `\`, which is undefined; in markup
% mode it is an invalid character, which the parser sees as bison's
% undefined token.
\version "2.26.0"

notes = { \key cis \
  \major c'4 }
#(display-scheme-music notes)
words = \lyricmode { a \
  b }
#(display-scheme-music words)
harmony = \chordmode { c \
  d }
#(display-scheme-music harmony)
figs = \figuremode { <6> \
  <5> }
#(display-scheme-music figs)

% Last, as the parser does not recover from this one.
\markup { a \
  b }
