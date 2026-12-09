//! A music font in an `-I` directory also gives the glyphs set as text
//! (`fetaText`: time signatures, fingerings, `\number`), not only those
//! taken from the .otf file directly (`fetaMusic`).  Upstream finds the
//! text font only in LilyPond's own font directory.  The font's .otf
//! files suffice for the SVG backend too, which upstream draws from SVG
//! fonts only.

use std::path::Path;
use std::process::Command;

/// `data` with each occurrence of `from` replaced by `to`, which has the
/// same length, both as ASCII and as UTF-16BE (the name table's two
/// encodings).
fn rename(data: &[u8], from: &str, to: &str) -> Vec<u8> {
  assert_eq!(from.len(), to.len());
  let utf16 = |s: &str| -> Vec<u8> { s.bytes().flat_map(|b| [0, b]).collect() };
  let mut data = data.to_vec();
  for (from, to) in [
    (from.as_bytes().to_vec(), to.as_bytes().to_vec()),
    (utf16(from), utf16(to)),
  ] {
    let mut i = 0;
    while i + from.len() <= data.len() {
      if data[i..i + from.len()] == from[..] {
        data[i..i + from.len()].copy_from_slice(&to);
        i += from.len();
      } else {
        i += 1;
      }
    }
  }
  data
}

#[test]
fn music_font_from_include_path_sets_text() {
  let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("music_font_text");
  let _ = std::fs::remove_dir_all(&work);
  let fonts = work.join("fonts");
  std::fs::create_dir_all(&fonts).expect("work directory");
  // An alternative music font: Emmentaler under another name, inside the
  // files too, as the text font is found by its family name.
  let otf = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/fonts/otf");
  for entry in std::fs::read_dir(&otf).expect("font directory") {
    let name = entry
      .expect("font")
      .file_name()
      .into_string()
      .expect("UTF-8 name");
    if let Some(rest) = name.strip_prefix("emmentaler-") {
      let data = std::fs::read(otf.join(&name)).expect("font");
      std::fs::write(
        fonts.join(format!("gravelotte-{rest}")),
        rename(&data, "Emmentaler", "Gravelotte"),
      )
      .expect("font copy");
    }
  }
  let names = work.join("fonts.txt");
  // Writes the PostScript names of the fonts the markups are set in.
  let score = format!(
    r##"\version "2.26.0"
\paper {{ property-defaults.fonts.music = "gravelotte" }}
#(define out (open-output-file "{}"))
#(define (font-names expr)
   (cond ((not (pair? expr)) '())
         ((memq (car expr) '(glyph-string named-glyph))
          (list (if (eq? (car expr) 'glyph-string)
                    (caddr expr)
                    (ly:font-name (cadr expr)))))
         (else (append (font-names (car expr)) (font-names (cdr expr))))))
#(define-markup-command (fonts layout props m) (markup?)
   (let ((stencil (interpret-markup layout props m)))
     (format out "~a\n" (font-names (ly:stencil-expr stencil)))
     (force-output out)
     stencil))
\markup \fonts \number "3"
\markup \fonts \musicglyph "scripts.trill"
"##,
    // A Scheme string: Windows paths have backslashes.
    names
      .display()
      .to_string()
      .replace('\\', "\\\\")
      .replace('"', "\\\"")
  );
  std::fs::write(work.join("score.ly"), score).expect("score");

  let output = Command::new(env!("CARGO_BIN_EXE_lilytub"))
    .args(["-dbackend=svg", "-I"])
    .arg(&fonts)
    .arg("score.ly")
    .current_dir(&work)
    .env_remove("LILYTUB_INCLUDE")
    .output()
    .expect("lilytub");
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed:\n{stderr}");

  let written = std::fs::read_to_string(&names).expect("font names");
  assert_eq!(written, "(Gravelotte-20)\n(Gravelotte-20)\n");

  // There are no SVG fonts for it, so the SVG backend draws the glyphs
  // with their outlines from the .otf files: the trill starts where it
  // does in Emmentaler's SVG font ("M-232 278c-41 0", the other way round).
  assert!(
    !stderr.contains("cannot find SVG font"),
    "glyphs left out:\n{stderr}"
  );
  let svg = std::fs::read_to_string(work.join("score.svg")).expect("SVG");
  assert_eq!(svg.matches("<path ").count(), 2, "{svg}");
  assert!(svg.contains(r#" d="M-232 278C-207 278"#), "{svg}");
}
