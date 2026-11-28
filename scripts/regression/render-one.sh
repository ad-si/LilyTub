#!/usr/bin/env bash
# render-one.sh SIDE FILE: renders FILE to SVG into $REGRESSION_DIR/SIDE/NAME,
# with lilytub (SIDE=ours) or the reference lilypond (SIDE=ref).
set -u
side="$1"
f="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
name="$(basename "$f" .ly)"
root="$(cd "$(dirname "$0")/../.." && pwd)"
d="$REGRESSION_DIR/$side/$name"
rm -rf "$d"
mkdir -p "$d"
cp "$f" "$d/"
case "$side" in
  ours) prog="$root/target/debug/lilytub" ;;
  ref) prog="${LILYPOND:-lilypond}" ;;
esac
# --svg selects the SVG backend and only the SVG format, so that tests
# with warning-as-error do not stop on "ignoring unsupported formats".
(cd "$d" && timeout 300 "$prog" --svg -I "$(dirname "$f")" "$name.ly" > log.txt 2>&1; echo "exit $?" >> log.txt)
