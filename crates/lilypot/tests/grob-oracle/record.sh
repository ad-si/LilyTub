#!/usr/bin/env bash
# Records GNU LilyPond's output for the oracle programs in this directory
# (*.ly) as *.expected.  The programs need LilyPond's engravers and layout,
# so they cannot run in LilyPot yet; the unit tests of
# crates/lilypot/src/grob rebuild the grobs by hand and compare what
# LilyPot computes for them with these files.
set -eu
cd "$(dirname "$0")"
for file in *.ly; do
  "${LILYPOND:-lilypond}" --loglevel=ERROR -dno-print-pages "$file" > "${file%.ly}.expected"
done
