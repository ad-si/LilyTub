// The text fonts in LilyTub's data files, which the page registers to
// draw the SVG text with the fonts LilyTub measured it with.  Shared by
// the playground's worker and LilyTub Studio's engine.

const TEXT_FONTS = [
  [/^fonts\/otf\/C059-(\w+)\.otf$/, "C059"],
  [/^fonts\/otf\/NimbusSans-(\w+)\.otf$/, "Nimbus Sans"],
  [/^fonts\/otf\/NimbusMonoPS-(\w+)\.otf$/, "Nimbus Mono PS"],
  [/^fonts\/otf\/texgyreschola-(\w+)\.otf$/, "TeX Gyre Schola"],
  [/^fonts\/otf\/texgyreheros-(\w+)\.otf$/, "TeX Gyre Heros"],
  [/^fonts\/otf\/texgyrecursor-(\w+)\.otf$/, "TeX Gyre Cursor"],
]

function fontStyle(variant) {
  const v = variant.toLowerCase()
  const bold = v.startsWith("bold") || v.startsWith("bd")
  const italic = v.includes("ita")
  return { weight: bold ? "700" : "400", style: italic ? "italic" : "normal" }
}

/** The face of the text font at `path` in the data directory (such as
 * "fonts/otf/C059-Roman.otf"), as `{ family, weight, style }`, or null
 * where it is no text font. */
export function textFont(path) {
  for (const [pattern, family] of TEXT_FONTS) {
    const match = path.match(pattern)
    if (match) return { family, ...fontStyle(match[1]) }
  }
  return null
}
