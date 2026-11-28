//! MIDI output: everything a score sounds like, and the writing of it to a
//! MIDI file (lily/performance.cc, lily/performance-scheme.cc).

use std::cell::{Cell, RefCell};

use lilypot_scheme::{Object, R, Value, apply, prim};

use crate::file_name::FileName;
use crate::ly_module;
use crate::moment::Moment;
use crate::music_output::MusicOutput;
use crate::output_def::OutputDef;
use crate::prob::Prob;
use crate::scm::{assert_smob, assert_type};
use crate::warn;

use super::audio::{AudioElementRef, AudioStaff, AudioTextType};
use super::chunk::MidiHeader;
use super::stream::MidiStream;

pub struct Performance {
    pub audio_staffs: RefCell<Vec<&'static AudioStaff>>,
    audio_elements: RefCell<Vec<AudioElementRef>>,
    start_mom: Cell<Moment>,
    pub midi: Cell<Option<&'static OutputDef>>,
    pub ports: Cell<bool>,
    /// List of headers (innermost is first).
    headers: Cell<Value>,
    this: Cell<Value>,
}

impl Performance {
    pub fn new(ports: bool) -> &'static Performance {
        let value = Value::foreign(Performance {
            audio_staffs: RefCell::new(Vec::new()),
            audio_elements: RefCell::new(Vec::new()),
            start_mom: Cell::new(Moment::INFINITY),
            midi: Cell::new(None),
            ports: Cell::new(ports),
            headers: Cell::new(Value::NIL),
            this: Cell::new(Value::FALSE),
        });
        let performance = value.downcast::<Performance>().expect("performance");
        performance.this.set(value);
        performance
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    /// The list of headers (innermost is first).
    pub fn get_headers(&self) -> Value {
        self.headers.get()
    }

    /// Adds to the front of the list of headers.  The front header is
    /// considered the innermost header.
    pub fn push_header(&self, header: Value) {
        assert!(ly_module::is_module(header));
        self.headers.set(Value::cons(header, self.headers.get()));
    }

    fn output(&self, midi_stream: &mut MidiStream, performance_name: &str) -> R<()> {
        let audio_staffs = self.audio_staffs.borrow().clone();
        if audio_staffs.len() > usize::from(u16::MAX) {
            warn::programming_error(&format!("too many MIDI tracks: {}", audio_staffs.len()), "");
        }
        let num_tracks = audio_staffs.len() as u16;

        midi_stream.write_chunk(&MidiHeader::new(1, i32::from(num_tracks), 384))?;
        warn::debug_output("Track...", false, "");

        for (i, &s) in audio_staffs.iter().enumerate().take(usize::from(num_tracks)) {
            if s.is_control_track() {
                // The control track, created by Control_track_performer,
                // should contain a placeholder for the name of the MIDI
                // sequence as its initial audio element.  Fill in the name
                // of the sequence to this element before outputting MIDI.
                assert!(!s.audio_items.borrow().is_empty());
                let first = s.audio_items.borrow()[0];
                let Some(text) = first.as_text() else { panic!("the control track does not start with a text") };
                assert!(text.type_ == AudioTextType::TrackName);
                assert!(*text.text_string.borrow() == "control track");
                if !performance_name.is_empty() {
                    *text.text_string.borrow_mut() = performance_name.to_owned();
                    *s.track_name.borrow_mut() = performance_name.to_owned();
                } else {
                    // This is an efficiency misdemeanor, but the control
                    // track is not expected to be humongous in size.
                    s.audio_items.borrow_mut().remove(0);
                }
            }

            warn::debug_output(&format!("[{i}"), true, "");
            let track_name = s.track_name.borrow().clone();
            if !track_name.is_empty() {
                warn::debug_output(&format!(" {track_name}"), false, "");
            }
            s.output(midi_stream, i as i32, self.ports.get(), self.start_mom.get())?;
            warn::debug_output("]", false, "");
        }
        warn::debug_output("", true, "");
        Ok(())
    }

    /// Registers an element; `cause` is the event that locates diagnostics
    /// about it.
    pub fn add_element(&self, p: impl Into<AudioElementRef>, cause: Option<&'static Prob>) {
        let p = p.into();
        self.audio_elements.borrow_mut().push(p);
        p.element().set_cause(cause);
    }

    /// Writes the MIDI file `out`.  The name of the performance replaces
    /// the placeholder at the start of the control track, which works only
    /// once per performance.
    pub fn write_output(&self, out: &str, performance_name: &str) -> R<()> {
        let mut out = out.to_owned();
        if out == "-" {
            out = "lelie.midi".to_owned();
        }

        // Maybe a bit crude, but we had this before
        out = FileName::new(&out).to_string();

        if self.audio_staffs.borrow().is_empty() {
            // The only known way to get here is to skip the entire piece
            // with skipTypesetting.
            warn::warning(&format!("cannot create a zero-track MIDI file; skipping `{out}'"), "");
            return Ok(());
        }

        let mut midi_stream = MidiStream::new(&out);
        warn::message(&format!("MIDI output to `{out}'...\n"), true, "");

        self.output(&mut midi_stream, performance_name)?;

        if let Some(after_writing) = self.midi.get().and_then(|midi| midi.c_variable("after-writing"))
            && after_writing.is_procedure()
        {
            apply(after_writing, &[self.value(), Value::str(&out)])?;
        }
        // As upstream, the file gets its name only now, after the hook ran.
        midi_stream.close();
        Ok(())
    }
}

impl MusicOutput for Performance {
    fn class_name(&self) -> &'static str {
        "Performance"
    }

    fn process(&self) -> R<()> {
        // Find the first Audio_item in the performance, so all staves start
        // at the same tick.
        let mut start_mom = self.start_mom.get();
        for elem in self.audio_elements.borrow().iter() {
            if let Some(col) = elem.as_item().and_then(|item| item.get_column())
                && col.when() < start_mom
            {
                start_mom = col.when();
            }
        }
        self.start_mom.set(start_mom);
        Ok(())
    }
}

impl Object for Performance {
    fn type_name(&self) -> &'static str {
        "Performance"
    }
}

pub(crate) fn init() {
    prim!("ly:performance-headers", 1, 0, false, |a| {
        let p = assert_smob::<Performance>("ly_performance_headers", 1, a[0], "Performance")?;
        Ok(p.get_headers())
    });
    prim!("ly:performance-write", 3, 0, false, |a| {
        const SUBR: &str = "ly_performance_write";
        let p = assert_smob::<Performance>(SUBR, 1, a[0], "Performance")?;
        assert_type(a[1].is_string(), SUBR, 2, a[1], "string")?;
        assert_type(a[2].is_string(), SUBR, 3, a[2], "string")?;
        p.write_output(&a[1].as_string().unwrap_or_default(), &a[2].as_string().unwrap_or_default())?;
        Ok(Value::UNSPECIFIED)
    });
}
