#!/usr/bin/env bash
# Renders LilyPond's own regression tests (upstream/lilypond/input/regression)
# to SVG with lilytub and with the reference lilypond, and compares the files.
#
#   regression.sh ref [FILE...]       render with lilypond (once)
#   regression.sh ours [FILE...]      render with lilytub
#   regression.sh compare [CATEGORY...]
#                                     count identical/differing tests; list the
#                                     tests of the given categories (identical,
#                                     numeric, numeric-big, different,
#                                     ours-failed, ref-failed)
#
# Output goes to target/regression (REGRESSION_DIR overrides it).
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
export REGRESSION_DIR="${REGRESSION_DIR:-$root/target/regression}"
mode="${1:-compare}"
shift || true
case "$mode" in
  ours|ref)
    if [ "$#" -gt 0 ]; then printf '%s\n' "$@"; else ls "$root"/upstream/lilypond/input/regression/*.ly; fi |
      xargs -P "${JOBS:-8}" -n 1 "$root/scripts/regression/render-one.sh" "$mode"
    ;;
  compare)
    uv run --no-project python "$root/scripts/regression/compare.py" "$@"
    ;;
  *)
    echo "unknown mode: $mode" >&2
    exit 2
    ;;
esac
