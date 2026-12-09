//! `-dcrop-spaced`, a LilyTub extension: like `-dcrop`, the systems and
//! titles without the pages, but with the vertical spacing of the page
//! layout between them, at its natural length.

use std::path::Path;
use std::process::Command;

/// Four systems with a title; `paper` and `middle` (between the second
/// and the third system) vary the page layout.
fn score(paper: &str, middle: &str) -> String {
  format!(
    r#"\version "2.26.0"
\header {{ title = "Title" tagline = ##f }}
\paper {{ {paper} }}
\score {{
  {{ c'1 d'' \break e' f''' \break {middle} g' a'' \break b c'' }}
  \layout {{ }}
}}
"#
  )
}

/// The cropped SVG file that lilytub writes for `score` with `option`.
fn cropped(name: &str, option: &str, score: &str) -> String {
  let work = Path::new(env!("CARGO_TARGET_TMPDIR"))
    .join("crop_spaced")
    .join(name);
  let _ = std::fs::remove_dir_all(&work);
  std::fs::create_dir_all(&work).expect("work directory");
  std::fs::write(work.join("score.ly"), score).expect("score");
  let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
    .args(["--svg", option, "-dno-point-and-click", "score.ly"])
    .current_dir(&work)
    .output()
    .expect("lilytub");
  assert!(
    output.status.success(),
    "lilytub failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  std::fs::read_to_string(work.join("score.cropped.svg")).expect("cropped")
}

/// The height of the viewBox of an SVG file.
fn height(svg: &str) -> f64 {
  let start = svg.find("viewBox=\"").expect("a viewBox") + 9;
  let end = start + svg[start..].find('"').expect("the end of the viewBox");
  svg[start..end]
    .split_whitespace()
    .nth(3)
    .expect("a height")
    .parse()
    .expect("a number")
}

#[test]
fn ignores_page_breaks_and_stretching() {
  // Two pages filled to the bottom, so their systems are spread apart.
  let filled = cropped(
    "filled",
    "-dcrop-spaced",
    &score(
      "ragged-bottom = ##f ragged-last-bottom = ##f",
      "\\pageBreak",
    ),
  );
  // One page with natural spacing.
  let ragged = cropped(
    "ragged",
    "-dcrop-spaced",
    &score("ragged-bottom = ##t ragged-last-bottom = ##t", ""),
  );
  assert_eq!(filled, ragged);
}

#[test]
fn keeps_the_space_between_systems() {
  let paper = "ragged-last-bottom = ##t";
  let stacked = cropped("stacked", "-dcrop", &score(paper, ""));
  let spaced = cropped("spaced", "-dcrop-spaced", &score(paper, ""));
  // Three gaps between the systems and one below the title, each at
  // least the default padding of 1 staff space.
  assert!(
    height(&spaced) >= height(&stacked) + 4.0,
    "-dcrop-spaced: {}, -dcrop: {}",
    height(&spaced),
    height(&stacked)
  );
}
