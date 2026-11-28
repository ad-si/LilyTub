#!/usr/bin/env bash
# Regenerates the *.expected files in this directory: reference results
# for the parts of the skyline, spring and simple-spacer ports that
# cannot be reached from Scheme.
#
# The upstream C++ classes are compiled as they are, without Guile (see
# shim/), and driven by harness.cc.  The unit tests of the Rust modules
# replay the same scenarios and compare with the recorded output.
#
#   LILYPOND_SRC=/path/to/lilypond crates/lilytub/tests/cxx/run.sh
#
# The compiler's default contraction of multiply-add is kept: on arm64,
# Clang fuses `a * b + c` within an expression, as it does in the build
# of the reference LilyPond, and LilyTub does the same there
# (misc::contract).  Recorded on arm64; on x86-64 neither fuses.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
src="${LILYPOND_SRC:-$here/../../../../upstream/lilypond}"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT

# Only the Simple_spacer class: the rest of the file needs grobs.
sed '/^\/\*\*\*\*\*\*\*\*/,$d' "$src/lily/simple-spacer.cc" > "$build/simple-spacer-class.cc"

# The headers of the classes under test are copied next to the stand-ins
# for the headers that need Guile or grobs, because a header finds the
# files it includes in its own directory first.
mkdir "$build/include"
cp "$here"/shim/*.hh "$build/include"
for header in box skyline skyline-pair spring simple-spacer lily-proto; do
  cp "$src/lily/include/$header.hh" "$build/include"
done

"${CXX:-c++}" -std=c++17 -O2 -Wno-everything \
  -I"$build/include" -I"$src/flower/include" \
  "$here/harness.cc" "$build/simple-spacer-class.cc" \
  "$src/lily/skyline.cc" "$src/lily/skyline-pair.cc" "$src/lily/spring.cc" "$src/lily/box.cc" \
  "$src/flower/interval.cc" "$src/flower/offset.cc" \
  -o "$build/harness"

for section in skyline spring simple-spacer; do
  "$build/harness" "$section" > "$here/$section.expected" 2> "$build/$section.stderr"
  echo "$section: $(wc -l < "$here/$section.expected") lines, $(grep -c . "$build/$section.stderr" || true) messages"
done

# Line breaking: all of simple-spacer.cc and constrained-breaking.cc, on
# stand-ins for the grob classes and for Guile (shim-breaking/), driven
# by breaking.cc.
mkdir "$build/include-breaking"
cp "$here"/shim-breaking/*.hh "$build/include-breaking"
for header in spring simple-spacer lily-proto column-x-positions constrained-breaking; do
  cp "$src/lily/include/$header.hh" "$build/include-breaking"
done

"${CXX:-c++}" -std=c++17 -O2 -Wno-everything \
  -I"$build/include-breaking" -I"$src/flower/include" \
  "$here/breaking.cc" "$src/lily/simple-spacer.cc" "$src/lily/constrained-breaking.cc" \
  "$src/lily/spring.cc" "$src/lily/column-x-positions.cc" "$src/flower/interval.cc" \
  -o "$build/breaking"

"$build/breaking" > "$here/breaking.expected" 2> "$build/breaking.stderr"
echo "breaking: $(wc -l < "$here/breaking.expected") lines, $(grep -c . "$build/breaking.stderr" || true) messages"
if [ -n "${KEEP_FULL:-}" ]; then
  "$build/breaking" full > "$KEEP_FULL" 2> /dev/null
fi

# libc++'s sorting algorithms (crates/lilytub/src/cxx_sort.rs).  The
# reference LilyPond is built against the libc++ 21 headers of the macOS
# 26.5 SDK (`otool -l $(which lilypond)`: LC_BUILD_VERSION sdk 26.5);
# SORT_SDK selects another one.
sdk="${SORT_SDK:-/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk}"
"${CXX:-c++}" -std=c++20 -O2 -isysroot "$sdk" "$here/sort.cc" -o "$build/sort"
"$build/sort" > "$here/sort.expected"
echo "sort: $(wc -l < "$here/sort.expected") lines"
