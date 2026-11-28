#!/usr/bin/env bash
# Differential tests of the `ly:` engine procedures against GNU LilyPond.
#
#   ly-tests.sh record [FILE...]   record LilyPond's output as FILE.expected
#   ly-tests.sh diff [FILE...]     compare lilytub with FILE.expected
#
# Without FILE arguments all programs in crates/lilytub/tests/ly are used.
# Programs named *-noinit.scm run with --lilytub-no-init, i.e. without
# LilyPond's Scheme runtime loaded.
set -u

root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/crates/lilytub/tests/ly"
mode="${1:-diff}"
shift || true

if [ "$#" -gt 0 ]; then
  files=("$@")
else
  files=("$dir"/*.scm)
fi

status=0
for file in "${files[@]}"; do
  file="$(cd "$(dirname "$file")" && pwd)/$(basename "$file")"
  expected="${file%.scm}.expected"
  case "$mode" in
    record)
      work="$(mktemp -d)"
      printf '#(load "%s")\n' "$file" > "$work/wrapper.ly"
      if ! (cd "$work" && "${LILYPOND:-lilypond}" --loglevel=ERROR wrapper.ly > "$expected" 2> "$work/stderr.txt"); then
        echo "lilypond failed on $file"
        head -5 "$work/stderr.txt"
        status=1
      fi
      ;;
    diff)
      flags=()
      case "$file" in *-noinit.scm) flags=(--lilytub-no-init) ;; esac
      if "$root/target/debug/lilytub" "${flags[@]}" --lilytub-load "$file" 2>&1 | diff -u "$expected" - > /tmp/lilytub-ly-diff.txt; then
        echo "ok   $(basename "$file")"
      else
        echo "FAIL $(basename "$file")"
        head -40 /tmp/lilytub-ly-diff.txt
        status=1
      fi
      ;;
    *)
      echo "unknown mode: $mode" >&2
      exit 2
      ;;
  esac
done
exit "$status"
