% Fontconfig skips an application font directory it cannot read, without
% failing: ly:font-config-add-directory reports no error for a directory
% that does not exist.
\version "2.26.0"

#(ly:font-config-add-directory "no-such-directory/")
#(display "after adding the directory\n")
