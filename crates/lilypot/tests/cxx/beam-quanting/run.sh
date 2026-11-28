#!/usr/bin/env bash
# Regenerates ../beam-quanting.expected: reference results for the port of
# lily/beam-quanting.cc (crates/lilypot/src/layout/beam_quanting.rs).
#
# Upstream's Beam_scoring_problem is compiled without Guile and grobs (see
# shim/), except for the parts that collect its data from the grobs
# (the constructor, init_instance_variables and the reading of the
# `details'); harness.cc fills in the data and runs the calculation of the
# initial positions and the scoring of the quants.  The unit tests of the
# Rust module replay the same scenarios and compare with the recorded
# output.
#
#   LILYPOND_SRC=/path/to/lilypond crates/lilypot/tests/cxx/beam-quanting/run.sh
#
# Contraction as in LilyPond's arm64 binary (clang's default
# -ffp-contract=on); without unrolling and vectorisation, which newer clangs
# apply to loops like minimise_least_squares' sums and which leave some
# products unfused, unlike the binary.  The port contracts the same sites.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
src="${LILYPOND_SRC:-$here/../../../../../upstream/lilypond}"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT

# Drops the functions that need grobs, each from the line with its return
# type to the closing brace.
awk '
  /^get_detail \(/ || /^Beam_quant_parameters::fill/ || /^Beam_scoring_problem::init_instance_variables/ \
    || /^Beam_scoring_problem::Beam_scoring_problem/ { skipping = 1; have_prev = 0 }
  skipping { if ($0 == "}") skipping = 0; next }
  { if (have_prev) print prev; prev = $0; have_prev = 1 }
  END { if (have_prev) print prev }
' "$src/lily/beam-quanting.cc" > "$build/beam-quanting-class.cc"

# The headers of the class under test are copied next to the stand-ins
# for the headers that need Guile or grobs, because a header finds the
# files it includes in its own directory first.
mkdir "$build/include"
cp "$here"/shim/*.hh "$build/include"
for header in beam-scoring-problem stem-info interval-minefield least-squares lily-proto; do
  cp "$src/lily/include/$header.hh" "$build/include"
done

"${CXX:-c++}" -std=c++17 -O2 -ffp-contract=on -fno-unroll-loops -fno-vectorize -fno-slp-vectorize -Wno-everything \
  -I"$build/include" -I"$src/flower/include" \
  "$here/harness.cc" "$build/beam-quanting-class.cc" \
  "$src/lily/interval-minefield.cc" "$src/lily/least-squares.cc" \
  "$src/flower/libc-extension.cc" "$src/flower/std-string.cc" "$src/flower/string-convert.cc" \
  "$src/flower/interval.cc" "$src/flower/offset.cc" \
  -o "$build/harness"

"$build/harness" > "$here/../beam-quanting.expected" 2> "$build/stderr"
echo "beam-quanting: $(wc -l < "$here/../beam-quanting.expected") lines, $(grep -c . "$build/stderr" || true) messages"
sort "$build/stderr" | uniq -c
