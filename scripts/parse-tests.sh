#!/usr/bin/env bash
# Differential tests against GNU LilyPond with .ly programs that print
# what they observe; the output must match LilyPond's.
#
#   parse-tests.sh record [FILE...]   record LilyPond's output as FILE.expected
#   parse-tests.sh diff [FILE...]     compare lilypot with FILE.expected
#
# Without FILE arguments, all programs of the suites named in SUITES
# (default: "parse trace engravers pages layout typeset") under crates/lilypot/tests are used:
#   parse     what the parser produces (display-scheme-music etc.)
#   trace     the stream events and contexts produced by the iterators
#   engravers the grobs engravers make of music, without typesetting
#   pages     the pages produced by page breaking and page layout
#   layout    position and size of every grob
#             after page layout
#   typeset   beams, stems, rests and tuplets after typesetting
set -u

root="$(cd "$(dirname "$0")/.." && pwd)"
mode="${1:-diff}"
shift || true

if [ "$#" -gt 0 ]; then
  files=("$@")
else
  files=()
  for suite in ${SUITES:-parse trace engravers pages layout typeset}; do
    files+=("$root/crates/lilypot/tests/$suite"/*.ly)
  done
fi

# Prints the program's standard output, then its diagnostics and exit
# status.  The two streams are kept apart because their interleaving
# depends on buffering.
run() {
  # The layout suite inspects the typeset grobs and needs no output files.
  local flags=()
  case "$file" in */tests/layout/*) flags=(-dno-print-pages) ;; esac
  (cd "$work" && "$1" --loglevel=WARN "${flags[@]}" "$file" > stdout.txt 2> stderr.txt; echo "exit status: $?" >> stderr.txt)
  cat "$work/stdout.txt"
  echo "--- diagnostics ---"
  cat "$work/stderr.txt"
}

status=0
for file in "${files[@]}"; do
  file="$(cd "$(dirname "$file")" && pwd)/$(basename "$file")"
  expected="${file%.ly}.expected"
  work="$(mktemp -d)"
  case "$mode" in
    record)
      run "${LILYPOND:-lilypond}" > "$expected"
      ;;
    diff)
      if run "$root/target/debug/lilypot" | diff -u "$expected" - > /tmp/lilypot-parse-diff.txt; then
        echo "ok   $(basename "$file")"
      else
        echo "FAIL $(basename "$file")"
        head -"${DIFF_LINES:-40}" /tmp/lilypot-parse-diff.txt
        status=1
      fi
      ;;
    *)
      echo "unknown mode: $mode" >&2
      exit 2
      ;;
  esac
  rm -rf "$work"
done
exit "$status"
