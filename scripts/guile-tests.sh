#!/usr/bin/env bash
# Differential tests of the Scheme interpreter against GNU Guile.
#
#   guile-tests.sh record [FILE...]   record Guile's output as FILE.expected
#   guile-tests.sh diff [FILE...]     compare lilypot-scheme with FILE.expected
#
# Without FILE arguments all programs in crates/scheme/tests/guile are used.
set -u

root="$(cd "$(dirname "$0")/.." && pwd)"
dir="$root/crates/scheme/tests/guile"
mode="${1:-diff}"
shift || true

if [ "$#" -gt 0 ]; then
  files=("$@")
else
  files=("$dir"/*.scm)
fi

status=0
for file in "${files[@]}"; do
  expected="${file%.scm}.expected"
  case "$mode" in
    record)
      if ! "${GUILE:-guile}" --no-auto-compile -L "$dir" -s "$file" > "$expected" 2> /dev/null; then
        echo "guile failed on $file"
        status=1
      fi
      ;;
    diff)
      if "$root/target/debug/lilypot-scheme" -L "$dir" "$file" 2>&1 | diff -u "$expected" - > /tmp/lilypot-guile-diff.txt; then
        echo "ok   $(basename "$file")"
      else
        echo "FAIL $(basename "$file")"
        head -30 /tmp/lilypot-guile-diff.txt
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
