//! The krilla backend (`-dbackend=krilla`), a LilyTub extension that
//! writes PDF files without Ghostscript (which only converts EPS images
//! and embedded PostScript).  Nothing to compare it with byte
//! for byte, so this checks the structure of the PDF: pages, links,
//! outline, metadata and that fonts are embedded.  The objects that are
//! not streams are packed in compressed object streams, which `expand`
//! inflates.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCORE: &str = r##"\version "2.26.0"
\header { title = "Krilla Test" pdfauthor = "Somebody" }
\markuplist \table-of-contents
\tocItem \markup "First"
\score {
  \new Staff {
    c'4\f \override NoteHead.color = #red d'2 e'4
    \once \override TextScript.rotation = #'(30 0 0)
    f'1^"rot" ^\markup \with-url "https://example.org/" "link"
    g'2\glissando a'2\< b'1\!\fermata
    c''2^\markup { \draw-circle #1 #0.1 ##f
                   \path #0.2 #'((moveto 0 0) (lineto 1 1) (curveto 1 2 2 2 2 1) (closepath))
                   \draw-dashed-line #'(3 . 0) }
  }
}
\pageBreak
\tocItem \markup "Second"
\score { { \repeat unfold 4 { c'4 d' e' f' } } }
"##;

fn run(name: &str, args: &[&str]) -> (PathBuf, Output) {
  run_with(name, args, &[("score.ly", SCORE)])
}

/// Runs lilytub on `score.ly` in a directory with `files`.
fn run_with(
  name: &str,
  args: &[&str],
  files: &[(&str, &str)],
) -> (PathBuf, Output) {
  run_env(name, args, files, &[])
}

/// `run_with`, with the environment variables `env` set.
fn run_env(
  name: &str,
  args: &[&str],
  files: &[(&str, &str)],
  env: &[(&str, &Path)],
) -> (PathBuf, Output) {
  let work = Path::new(env!("CARGO_TARGET_TMPDIR"))
    .join("krilla_pdf")
    .join(name);
  let _ = std::fs::remove_dir_all(&work);
  std::fs::create_dir_all(&work).expect("work directory");
  for (file, contents) in files {
    std::fs::write(work.join(file), contents).expect("input file");
  }
  let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
    .args(args)
    .arg("score.ly")
    .envs(env.iter().copied())
    .current_dir(&work)
    .output()
    .expect("lilytub");
  (work, output)
}

/// The file followed by the contents of its object streams.
fn expand(pdf: &[u8]) -> Vec<u8> {
  let mut out = pdf.to_vec();
  let mut at = 0;
  while let Some(rel) = pdf[at..].windows(12).position(|w| w == b"/Type/ObjStm")
  {
    let dict = at + rel;
    let length_at = dict
      + pdf[dict..]
        .windows(8)
        .position(|w| w == b"/Length ")
        .expect("/Length")
      + 8;
    let digits = pdf[length_at..]
      .iter()
      .take_while(|b| b.is_ascii_digit())
      .count();
    let length: usize =
      std::str::from_utf8(&pdf[length_at..length_at + digits])
        .unwrap()
        .parse()
        .unwrap();
    let data = length_at
      + pdf[length_at..]
        .windows(7)
        .position(|w| w == b"stream\n")
        .expect("stream")
      + 7;
    out.extend(
      miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[data..data + length])
        .expect("inflate"),
    );
    at = data + length;
  }
  out
}

fn count(haystack: &[u8], needle: &str) -> usize {
  haystack
    .windows(needle.len())
    .filter(|w| *w == needle.as_bytes())
    .count()
}

#[test]
fn writes_pdf_without_ghostscript() {
  let (work, output) = run("pdf", &["-dbackend=krilla"]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(log.contains("Layout output to `score.pdf'"), "{log}");
  assert!(
    !log.contains("Converting to"),
    "Ghostscript was used\n{log}"
  );
  assert!(!work.join("score.ps").exists());

  let raw = std::fs::read(work.join("score.pdf")).expect("score.pdf");
  assert!(raw.starts_with(b"%PDF-"));
  // Packed: an object stream and a cross-reference stream, no table.
  assert_eq!(count(&raw, "/Type/ObjStm"), 1);
  assert_eq!(count(&raw, "/Type/XRef"), 1);
  assert_eq!(count(&raw, "\nxref\n"), 0);
  assert_eq!(count(&raw, "textedit://"), 0);
  let pdf = expand(&raw);
  assert_eq!(
    count(&pdf, "/Type/Page/")
      + count(&pdf, "/Type/Page\n")
      + count(&pdf, "/Type/Page>"),
    2,
    "two pages"
  );
  // Fonts are embedded as CFF: Emmentaler for the music, C059 for text.
  assert!(count(&pdf, "Emmentaler") > 0);
  assert!(count(&pdf, "/FontFile3") >= 2);
  // Links: point-and-click, the URL, and the table of contents.
  assert!(count(&pdf, "textedit://") > 10);
  assert_eq!(count(&pdf, "https://example.org/"), 1);
  assert!(count(&pdf, "/Dest") >= 2);
  // The outline and the metadata.
  assert!(count(&pdf, "/Outlines") > 0);
  assert_eq!(count(&pdf, "/Title(First)"), 1);
  assert_eq!(count(&pdf, "/Title(Second)"), 1);
  assert_eq!(count(&pdf, "/Title(Krilla Test)"), 1);
  assert_eq!(count(&pdf, "/Author(Somebody)"), 1);
}

#[test]
fn deterministic_output() {
  let mut pdfs = Vec::new();
  // In the same directory: the textedit links hold the score's path,
  // and the document IDs are hashes of the content.
  for _ in 0..2 {
    let (work, output) =
      run("deterministic", &["-dbackend=krilla", "-ddeterministic"]);
    assert!(
      output.status.success(),
      "lilytub failed\n{}",
      String::from_utf8_lossy(&output.stderr)
    );
    pdfs.push(std::fs::read(work.join("score.pdf")).expect("score.pdf"));
  }
  // The date Cairo uses; krilla leaves out the final apostrophe.
  assert_eq!(
    count(&expand(&pdfs[0]), "/CreationDate(D:19961006211000+02'00"),
    1
  );
  assert!(pdfs[0] == pdfs[1], "two runs give different files");
}

#[test]
fn ignores_other_formats() {
  let (work, output) = run("formats", &["-dbackend=krilla", "--ps"]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(log.contains("the krilla backend only writes PDF"), "{log}");
  assert!(!work.join("score.ps").exists());
  assert!(!work.join("score.pdf").exists());
}

#[test]
fn default_for_pdf_only() {
  let (work, output) = run("default", &[]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(log.contains("Layout output to `score.pdf'"), "{log}");
  assert!(work.join("score.pdf").exists());

  // PostScript needs the PS backend; no Ghostscript is involved.
  let (work, output) = run("ps", &["--ps"]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(!log.contains("krilla"), "{log}");
  assert!(work.join("score.ps").exists());
}

#[test]
fn embeds_eps_and_postscript() {
  if Command::new("gs").arg("--version").output().is_err() {
    eprintln!("skipped: Ghostscript (gs) is not installed");
    return;
  }
  const EPS: &str = "%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 10 20 110 70
0 0 1 setrgbcolor
10 20 100 50 rectfill
showpage
";
  // The logo in the footer of both pages, and again in the markup.
  const EPS_SCORE: &str = r##"\version "2.26.0"
\paper { oddFooterMarkup = \markup \epsfile #X #10 "box.eps" evenFooterMarkup = \oddFooterMarkup }
\markup { \epsfile #X #20 "box.eps" \postscript "0 0 moveto 5 3 lineto stroke" }
{ c'1 \pageBreak d'1 }
"##;
  let (work, output) =
    run_with("eps", &[], &[("score.ly", EPS_SCORE), ("box.eps", EPS)]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(log.contains("Layout output to `score.pdf'"), "{log}");
  assert!(!log.contains("warning"), "{log}");
  let pdf = expand(&std::fs::read(work.join("score.pdf")).expect("score.pdf"));
  // One form for the EPS image, embedded once with its bounding box,
  // and one of the page's size for the PostScript.
  assert_eq!(count(&pdf, "/Subtype/Form"), 2);
  assert_eq!(count(&pdf, "/BBox[0 0 100 50]"), 1);
}

#[test]
fn fails_without_ghostscript_for_postscript() {
  const PS_SCORE: &str = r##"\version "2.26.0"
\markup \postscript "0 0 moveto 5 3 lineto stroke"
{ c'1 }
"##;
  // A `PATH` without Ghostscript.
  let empty = Path::new(env!("CARGO_TARGET_TMPDIR"))
    .join("krilla_pdf")
    .join("empty-path");
  std::fs::create_dir_all(&empty).expect("empty directory");
  let (work, output) =
    run_env("no-gs", &[], &[("score.ly", PS_SCORE)], &[("PATH", &empty)]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(!output.status.success(), "lilytub succeeded\n{log}");
  assert!(
    log.contains("error: EPS images and embedded PostScript need Ghostscript"),
    "{log}"
  );
  assert!(
    !work.join("score.pdf").exists(),
    "a PDF file was written\n{log}"
  );

  // Scores without PostScript don't need it.
  let (work, output) = run_env(
    "no-gs-needed",
    &[],
    &[("score.ly", SCORE)],
    &[("PATH", &empty)],
  );
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  assert!(work.join("score.pdf").exists());
}

/// Bookmarks come from the `\tocItem`s, also without a typeset
/// `\table-of-contents` and in other bookparts than the table, and keep
/// their nesting; a plain `\label` makes none.  Cairo, which the backend
/// ports, makes untitled bookmarks in all these cases.
#[test]
fn outline_from_toc_items() {
  let score = r#"\version "2.26.0"
\book {
  \bookpart { \markuplist \table-of-contents }
  \bookpart {
    \tocItem Mass \markup "Mass"
    \tocItem Mass.Kyrie \markup "Kyrie"
    { c'1 \label #'plain }
  }
  \bookpart { \tocItem Mass.Gloria \markup "Gloria" { d'1 } }
}
"#;
  let (work, output) =
    run_with("outline", &["-dbackend=krilla"], &[("score.ly", score)]);
  assert!(
    output.status.success(),
    "lilytub failed\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let pdf = expand(&std::fs::read(work.join("score.pdf")).expect("score.pdf"));
  assert_eq!(count(&pdf, "/Title(Mass)"), 1);
  assert_eq!(count(&pdf, "/Title(Kyrie)"), 1);
  assert_eq!(count(&pdf, "/Title(Gloria)"), 1);
  assert_eq!(count(&pdf, "/Title()"), 0, "untitled bookmark");
  // Mass has two children; the outline counts the three items.
  assert_eq!(count(&pdf, "/Count 2") + count(&pdf, "/Count -2"), 1);
}

/// The operators that draw the pages, one per line.
fn page_contents(pdf: &[u8]) -> Vec<String> {
  let mut out = Vec::new();
  let mut at = 0;
  while let Some(rel) = pdf[at..].windows(7).position(|w| w == b"stream\n") {
    at += rel + 7;
    // Other streams (fonts, metadata) set no transform.
    if let Ok(data) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[at..])
      && count(&data, " cm") > 0
    {
      out.push(String::from_utf8_lossy(&data).into_owned());
    }
  }
  out
}

fn operators(content: &str, operator: &str) -> usize {
  content
    .split_ascii_whitespace()
    .filter(|w| *w == operator)
    .count()
}

fn draw(name: &str, music: &str) -> String {
  let score =
    format!("\\version \"2.26.0\"\n\\paper {{ tagline = ##f }}\n{music}\n");
  let (work, output) =
    run_with(name, &["-dbackend=krilla"], &[("score.ly", &score)]);
  let log = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed\n{log}");
  let pdf = std::fs::read(work.join("score.pdf")).expect("score.pdf");
  let pages = page_contents(&pdf);
  assert_eq!(pages.len(), 1, "pages with drawings");
  pages.into_iter().next().unwrap()
}

/// Stems, bar lines and the like are most of a score's paths.  Outlines
/// with curves for their round corners made long scores more than twice as
/// large as LilyPond's (svenax/bagpipemusic#9).
#[test]
fn draws_boxes_without_curves() {
  let content = draw("boxes", "{ \\repeat unfold 32 { c'4 d' e' f' } }");
  assert_eq!(operators(&content, "c"), 0, "curves\n{content}");
  // At least the 128 stems, each filled and stroked.
  assert!(operators(&content, "B") >= 128, "{content}");

  // Coordinates of paths and glyphs have no more digits than can be seen.
  let mut coordinates = 0;
  for line in content.lines() {
    let words: Vec<&str> = line.split_ascii_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
      if matches!(*w, "m" | "l" | "Tm") && i >= 2 {
        for v in &words[i - 2..i] {
          let decimals = v.split_once('.').map_or(0, |(_, d)| d.len());
          assert!(decimals <= 3, "{v} in {line}");
          coordinates += 1;
        }
      }
    }
  }
  assert!(coordinates > 0);

  // Only two transforms, for paths and for glyphs: positions are not in
  // the transform, where they have more digits.
  let transforms: std::collections::BTreeSet<&str> = content
    .lines()
    .filter_map(|line| Some(line.split_once(" cm")?.0))
    .collect();
  assert_eq!(transforms.len(), 2, "{transforms:?}");
}

/// A box no wider or higher than its border is a line, and a dot if it is
/// neither.  In a translucent box, the border must not show through.
#[test]
fn draws_special_boxes() {
  let content = draw(
    "flat-box",
    r"\markup \filled-box #'(0 . 2) #'(0 . 0.5) #0.5",
  );
  assert_eq!(operators(&content, "S"), 1, "{content}");
  assert_eq!(operators(&content, "c"), 0, "{content}");

  let content = draw(
    "dot-box",
    r"\markup \filled-box #'(0 . 0.5) #'(0 . 0.5) #0.5",
  );
  assert_eq!(operators(&content, "f"), 1, "{content}");
  assert_eq!(operators(&content, "c"), 4, "{content}");

  let content = draw(
    "translucent-box",
    r##"\markup \with-color "#ff000080" \filled-box #'(0 . 2) #'(0 . 1) #0.5"##,
  );
  assert_eq!(operators(&content, "f"), 1, "{content}");
  assert_eq!(operators(&content, "B"), 0, "{content}");
  assert_eq!(operators(&content, "c"), 4, "{content}");
}
