//! Creates the "control track" of a MIDI sequence, which holds the tempo
//! changes, time signatures and markers (lily/control-track-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, sym};

use crate::context::Context;
use crate::midi::audio::{AudioElementRef, AudioItemRef, AudioStaff, AudioText, AudioTextType};
use crate::moment::Moment;
use crate::performer::{AudioElementInfo, announce_element};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct ControlTrackPerformer {
    control_track: Cell<Option<&'static AudioStaff>>,
}

impl ControlTrackPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ControlTrackPerformer { control_track: Cell::new(None) }))
    }

    fn add_text(&self, tr: &'static Translator, control_track: &'static AudioStaff, text_type: AudioTextType, s: &str) {
        let text = AudioText::new(text_type, s);
        control_track.add_audio_item(text);
        announce_element(tr, AudioElementInfo::new(text, None));
    }
}

impl TranslatorImpl for ControlTrackPerformer {
    fn class_name(&self) -> &'static str {
        "Control_track_performer"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_layout(&self) -> bool {
        false
    }
    fn is_performer(&self) -> bool {
        true
    }

    fn acknowledge_audio_element(&self, _tr: &'static Translator, info: AudioElementInfo) -> R<()> {
        // Elements are acknowledged after process_music, so there is a
        // control track (upstream does not check).
        let Some(control_track) = self.control_track.get() else { return Ok(()) };
        let AudioElementRef::Item(item) = info.elem else { return Ok(()) };
        match item {
            AudioItemRef::Tempo(_) | AudioItemRef::TimeSignature(_) => control_track.add_audio_item(item),
            AudioItemRef::Text(text) if text.type_ == AudioTextType::Marker => control_track.add_audio_item(item),
            _ => {}
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.control_track.get().is_some() {
            return Ok(());
        }
        let control_track = AudioStaff::new_control_track();
        self.control_track.set(Some(control_track));
        announce_element(tr, AudioElementInfo::new(control_track, None));

        let (major, minor, patch) = crate::LILYPOND_VERSION;
        // String_convert::pad_to (..., 30)
        let id_string = format!("{:<30}", format!("LilyPond {major}.{minor}.{patch}"));

        *control_track.track_name.borrow_mut() = "control track".to_owned();

        // The first audio element in the control track is a placeholder
        // for the name of the MIDI sequence.  Performance::output stores
        // the actual name in it before writing the track.
        self.add_text(tr, control_track, AudioTextType::TrackName, "control track");
        self.add_text(tr, control_track, AudioTextType::Text, "creator: ");
        self.add_text(tr, control_track, AudioTextType::Text, &id_string);
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        // There is no control track if skipTypesetting has skipped the
        // entire score, so that process_music was never called.
        if let Some(control_track) = self.control_track.get() {
            let offset = Moment::from_value(tr.get_property(sym!("midiSkipOffset")), Moment::ZERO);
            control_track.end_mom.set(tr.now_mom() + offset);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Control_track_performer", lilytub_scheme::Value::NIL, ControlTrackPerformer::create);
}
