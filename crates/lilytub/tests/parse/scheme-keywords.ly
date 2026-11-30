% Escaped words in markup mode that are Guile bindings rather than markup
% commands are Scheme identifiers, which are not markups.  Guile 3 has
% `include' and `include-from-path' syntax.
\version "2.26.0"

\markup { \include }
\markup { \include-from-path }
\markup { \add-to-load-path }
\markup { \define }
\markup { \no-such-command }

#(include "scheme-keywords.scm")
#(display included-from-ly)
#(newline)
