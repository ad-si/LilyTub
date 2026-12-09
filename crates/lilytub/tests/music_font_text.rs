//! A music font in an `-I` directory also gives the glyphs set as text
//! (`fetaText`: time signatures, fingerings, `\number`), not only those
//! taken from the .otf file directly (`fetaMusic`).  Upstream finds the
//! text font only in LilyPond's own font directory.  The font's .otf
//! files suffice for the SVG backend too, which upstream draws from SVG
//! fonts only.  A music font installed into LilyPond's own data
//! directory is found without -I, as LilyPond finds it.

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

/// Writes the Emmentaler fonts under another name, inside the files
/// too, as the text font is found by its family name: an alternative
/// music font.
fn write_music_font(fonts: &Path) {
  std::fs::create_dir_all(fonts).expect("font directory");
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
}

/// Typesets a score in the music font Gravelotte in `work` with the
/// command `configure` sets up, and checks that both the text and the
/// music glyphs come from it.
fn check_gravelotte(work: &Path, configure: impl FnOnce(&mut Command)) {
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

  let mut command = Command::new(env!("CARGO_BIN_EXE_lilytub"));
  command
    .arg("-dbackend=svg")
    .current_dir(work)
    .env_remove("LILYTUB_INCLUDE")
    .env_remove("LILYPOND_DATADIR");
  configure(&mut command);
  let output = command.arg("score.ly").output().expect("lilytub");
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

fn work_dir(name: &str) -> std::path::PathBuf {
  let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
  let _ = std::fs::remove_dir_all(&work);
  std::fs::create_dir_all(&work).expect("work directory");
  work
}

#[test]
fn music_font_from_include_path_sets_text() {
  let work = work_dir("music_font_text");
  let fonts = work.join("fonts");
  write_music_font(&fonts);
  check_gravelotte(&work, |command| {
    command.arg("-I").arg(&fonts);
  });
}

/// A LilyPond installation: `bin/lilypond` and its data directory.
fn fake_lilypond(prefix: &Path) -> std::path::PathBuf {
  let bin = prefix.join("bin");
  std::fs::create_dir_all(&bin).expect("bin");
  let exe = if cfg!(windows) {
    "lilypond.exe"
  } else {
    "lilypond"
  };
  std::fs::write(bin.join(exe), "").expect("lilypond");
  let datadir = prefix.join("share/lilypond/2.26.0");
  write_music_font(&datadir.join("fonts/otf"));
  datadir
}

#[test]
fn music_font_from_lilypond_installation_on_path() {
  let work = work_dir("music_font_lilypond_path");
  let prefix = work.join("lilypond");
  fake_lilypond(&prefix);
  let mut path = vec![prefix.join("bin")];
  path.extend(std::env::split_paths(
    &std::env::var_os("PATH").unwrap_or_default(),
  ));
  let path = std::env::join_paths(path).expect("PATH");
  check_gravelotte(&work, |command| {
    command.env("PATH", &path);
  });
}

#[test]
fn music_font_from_lilypond_datadir() {
  let work = work_dir("music_font_lilypond_datadir");
  let datadir = fake_lilypond(&work.join("lilypond"));
  check_gravelotte(&work, |command| {
    command.env("LILYPOND_DATADIR", &datadir);
  });
}
