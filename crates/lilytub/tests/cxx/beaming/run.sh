#!/usr/bin/env bash
# Regenerates ../beaming-pattern.expected: reference results for the port
# of lily/beaming-pattern.cc (crates/lilytub/src/layout/beaming_pattern.rs).
#
# Upstream's Beaming_pattern is compiled as it is, without Guile (see
# shim/), and driven by harness.cc through pseudo-random stem sequences,
# beat structures and tuplets.  The unit tests of the Rust module replay
# the same scenarios and compare with the recorded output.
#
#   LILYPOND_SRC=/path/to/lilypond crates/lilytub/tests/cxx/beaming/run.sh
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
src="${LILYPOND_SRC:-$here/../../../../../upstream/lilypond}"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT

# Without the constructor of Beaming_options that reads a context (and
# what follows it): the harness sets the options directly.
awk '/^Beaming_options::calc_period/ { exit } { if (NR > 1) print prev; prev = $0 }' \
  "$src/lily/beaming-pattern.cc" > "$build/beaming-pattern-class.cc"

# The header of the class under test is copied next to the stand-ins for
# the headers that need Guile, because a header finds the files it
# includes in its own directory first.
mkdir "$build/include"
cp "$here"/shim/*.hh "$build/include"
for header in beaming-pattern lily-proto misc; do
  cp "$src/lily/include/$header.hh" "$build/include"
done

"${CXX:-c++}" -std=c++17 -O2 -Wno-everything \
  -I"$build/include" -I"$src/flower/include" \
  "$here/harness.cc" "$build/beaming-pattern-class.cc" "$src/flower/rational.cc" \
  -o "$build/harness"

"$build/harness" > "$here/../beaming-pattern.expected" 2> "$build/stderr"
echo "beaming-pattern: $(wc -l < "$here/../beaming-pattern.expected") lines, $(grep -c . "$build/stderr" || true) messages"
