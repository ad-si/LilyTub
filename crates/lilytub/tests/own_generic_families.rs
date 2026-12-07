//! `font_config::use_own_generic_families`, which LilyTub Studio's
//! engine turns on: with the SVG backend, whose text fonts are the
//! generic families, the text is measured with LilyPond's own fonts, as
//! the page draws it, not with the system's fonts that Fontconfig's stock
//! configuration prefers (Verdana for `sans` on macOS).  A test binary
//! of its own, as the setting holds for the whole process.

use std::path::Path;

#[test]
fn generic_families_are_lilyponds_own_fonts() {
  let work =
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("own_generic_families");
  let _ = std::fs::remove_dir_all(&work);
  std::fs::create_dir_all(&work).expect("work directory");
  let fonts = work.join("fonts.txt");
  // Writes the PostScript names of the fonts each markup is set in.
  let score = format!(
    r##"\version "2.26.0"
#(define out (open-output-file "{}"))
#(define (font-names expr)
   (cond ((not (pair? expr)) '())
         ((eq? (car expr) 'glyph-string) (list (caddr expr)))
         (else (append (font-names (car expr)) (font-names (cdr expr))))))
#(define-markup-command (fonts layout props m) (markup?)
   (let ((stencil (interpret-markup layout props m)))
     (format out "~a\n" (font-names (ly:stencil-expr stencil)))
     (force-output out)
     stencil))
\markup \fonts \serif "Serif"
\markup \fonts \sans \bold "Sans"
\markup \fonts \typewriter \italic "Mono"
"##,
    // A Scheme string: Windows paths have backslashes.
    fonts
      .display()
      .to_string()
      .replace('\\', "\\\\")
      .replace('"', "\\\"")
  );
  let score_path = work.join("score.ly");
  std::fs::write(&score_path, score).expect("score");

  lilytub::font::font_config::use_own_generic_families();
  let args: Vec<String> = ["lilytub", "-dbackend=svg", "-o"]
    .into_iter()
    .map(str::to_owned)
    .chain([
      work.join("score").display().to_string(),
      score_path.display().to_string(),
    ])
    .collect();
  let code = lilytub_scheme::run(move || lilytub::cli::run(args));
  assert_eq!(code, 0, "lilytub failed");

  let written = std::fs::read_to_string(&fonts).expect("font names");
  assert_eq!(
    written,
    "(C059-Roman)\n(NimbusSans-Bold)\n(NimbusMonoPS-Italic)\n"
  );
}
