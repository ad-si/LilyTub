//! `$LILYTUB_INCLUDE`: its directories are searched as if given with
//! -I, for `\include`d files and music fonts alike, after the command
//! line's.

use std::path::Path;
use std::process::Command;

#[test]
fn include_env_directories_are_searched() {
  let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("include_env");
  let _ = std::fs::remove_dir_all(&work);
  let shared = work.join("shared");
  let first = work.join("first");
  let score_dir = work.join("score");
  for dir in [&shared, &first, &score_dir] {
    std::fs::create_dir_all(dir).expect("work directory");
  }
  // A music font that is nowhere else: Emmentaler under another name.
  let otf = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/fonts/otf");
  for entry in std::fs::read_dir(&otf).expect("font directory") {
    let name = entry
      .expect("font")
      .file_name()
      .into_string()
      .expect("UTF-8 name");
    if let Some(rest) = name.strip_prefix("emmentaler-") {
      std::fs::copy(otf.join(&name), shared.join(format!("sharedfont-{rest}")))
        .expect("font copy");
    }
  }
  std::fs::write(
    shared.join("settings.ily"),
    "\\paper { property-defaults.fonts.music = \"sharedfont\" }\n",
  )
  .expect("include");
  // Earlier directories win, -I's before the variable's.
  std::fs::write(first.join("notes.ily"), "notes = { c'4 }\n")
    .expect("include");
  std::fs::write(shared.join("notes.ily"), "notes = { (\n").expect("include");
  std::fs::write(score_dir.join("score.ly"), "\\version \"2.26.0\"\n\\include \"settings.ily\"\n\\include \"notes.ily\"\n{ \\notes }\n")
        .expect("score");

  let empty = work.join("empty");
  let paths = std::env::join_paths([&empty, &shared]).expect("path list");
  let run = |include: Option<&std::ffi::OsStr>| {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lilytub"));
    command
      .args(["-dbackend=svg", "-I"])
      .arg(&first)
      .arg("score.ly")
      .current_dir(&score_dir)
      .env_remove("LILYTUB_INCLUDE");
    if let Some(include) = include {
      command.env("LILYTUB_INCLUDE", include);
    }
    command.output().expect("lilytub")
  };

  let output = run(Some(&paths));
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "lilytub failed:\n{stderr}");
  assert!(
    score_dir.join("score.svg").is_file(),
    "no SVG written:\n{stderr}"
  );

  let output = run(None);
  assert!(
    !output.status.success(),
    "found settings.ily without $LILYTUB_INCLUDE"
  );
}
