//! The MIDI file being written (lily/midi-stream.cc).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};

use lilytub_scheme::R;

use crate::warn;

use super::chunk::Chunk;

/// C's `strerror`.
fn strerror(e: &io::Error) -> String {
  let text = e.to_string();
  match text.rfind(" (os error ") {
    Some(i) => text[..i].to_owned(),
    None => text,
  }
}

/// Writes go to a temporary file in the current directory, which takes the
/// place of the destination when the stream is closed.
pub struct MidiStream {
  out_file: File,
  tmp_file_name: String,
  dest_file_name: String,
}

impl MidiStream {
  pub fn new(file_name: &str) -> MidiStream {
    let mut tmp_file_name = String::new();
    let mut last_error = String::new();
    for _ in 0..10 {
      tmp_file_name =
        crate::lily_random::make_tmpfile_name("lilypond-tmp-midi");
      match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_file_name)
      {
        Ok(out_file) => {
          return MidiStream {
            out_file,
            tmp_file_name,
            dest_file_name: file_name.to_owned(),
          };
        }
        Err(e) => last_error = strerror(&e),
      }
    }
    warn::error(
      &format!("cannot create temp file: {tmp_file_name}: {last_error}"),
      "",
    )
  }

  pub fn write(&mut self, str: &[u8]) {
    if let Err(e) = self.out_file.write_all(str) {
      // Upstream passes the reason as the location of the message and
      // leaves the second placeholder without an argument.
      warn::error(
        &format!(
          "cannot write to file: `{}': {}",
          self.tmp_file_name,
          strerror(&e)
        ),
        "",
      );
    }
  }

  pub fn write_chunk(&mut self, midi: &dyn Chunk) -> R<()> {
    let str = midi.to_bytes()?;
    self.write(&str);
    Ok(())
  }

  /// Finishes the file and moves it to its destination (upstream's
  /// destructor).  A stream that is dropped without being closed leaves
  /// its temporary file behind, like upstream when a Scheme error
  /// unwinds the stack.
  pub fn close(self) {
    // Rust offers no way to see whether closing the file failed, so
    // upstream's "error writing MIDI file" cannot happen here.
    drop(self.out_file);

    if std::fs::rename(&self.tmp_file_name, &self.dest_file_name).is_err() {
      warn::error(
        &format!(
          "cannot rename `{}' to `{}'",
          self.tmp_file_name, self.dest_file_name
        ),
        "",
      );
    }
  }
}
