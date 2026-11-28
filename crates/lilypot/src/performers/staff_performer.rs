//! Performs a staff: sorts the audio items of the contexts below into
//! audio staves (MIDI tracks) and assigns their channel and instrument
//! (lily/staff-performer.cc).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use lilypot_scheme::{R, Value, apply, intern, sym};

use crate::context::Context;
use crate::midi::audio::{AudioControlChange, AudioInstrument, AudioStaff, AudioText, AudioTextType};
use crate::midi::cc_announcer::MidiControlChangeAnnouncer;
use crate::moment::Moment;
use crate::performer::{AudioElementInfo, announce_element};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{lily, warn};

thread_local! {
    // Upstream would prefer to have these in Performance, so that they
    // can be reset for each new MIDI file output.  For now, the last
    // Staff_performer cleans up during its finalize method.
    static STATIC_CHANNEL_MAP: RefCell<HashMap<String, i32>> = RefCell::new(HashMap::new());
    static CHANNEL_COUNT: Cell<i32> = const { Cell::new(0) };
    static STAFF_PERFORMER_COUNT: Cell<i32> = const { Cell::new(0) };
}

pub struct StaffPerformer {
    instrument_string: RefCell<String>,
    channel: Cell<i32>,
    /// Voice name -> audio staff, in the order of insertion.  Upstream
    /// uses an unordered map.
    staff_map: RefCell<Vec<(String, &'static AudioStaff)>>,
    channel_map: RefCell<HashMap<String, i32>>,
}

/// `Staff_performer::Midi_control_initializer`: announces the initial
/// values (if any) of the MIDI controls for a new audio staff.
struct MidiControlInitializer {
    performer: &'static Translator,
    audio_staff: &'static AudioStaff,
    channel: i32,
}

impl MidiControlChangeAnnouncer for MidiControlInitializer {
    fn get_property_value(&self, property_name: &str) -> Value {
        self.performer.get_property(intern(property_name))
    }

    fn do_announce(&self, item: &'static AudioControlChange) {
        item.item.channel.set(self.channel);
        self.audio_staff.add_audio_item(item);
        announce_element(self.performer, AudioElementInfo::new(item, None));
    }
}

impl StaffPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(StaffPerformer {
            instrument_string: RefCell::new(String::new()),
            channel: Cell::new(-1),
            staff_map: RefCell::new(Vec::new()),
            channel_map: RefCell::new(HashMap::new()),
        }))
    }

    fn staff_map_find(&self, voice: &str) -> Option<&'static AudioStaff> {
        self.staff_map.borrow().iter().find(|(v, _)| v == voice).map(|&(_, staff)| staff)
    }

    /// `staff_map_[voice] = audio_staff`
    fn staff_map_set(&self, voice: &str, audio_staff: &'static AudioStaff) {
        let mut staff_map = self.staff_map.borrow_mut();
        match staff_map.iter_mut().find(|(v, _)| v == voice) {
            Some(entry) => entry.1 = audio_staff,
            None => staff_map.push((voice.to_owned(), audio_staff)),
        }
    }

    fn new_audio_staff(&self, tr: &'static Translator, voice: &str) -> R<&'static AudioStaff> {
        let audio_staff = AudioStaff::new();
        audio_staff.merge_unisons.set(to_bool(tr.get_property(sym!("midiMergeUnisons"))));
        let track_name = format!("{}:{voice}", tr.context().id_string());
        if track_name != ":" {
            *audio_staff.track_name.borrow_mut() = track_name.clone();
            let name = AudioText::new(AudioTextType::TrackName, &track_name);
            audio_staff.add_audio_item(name);
            announce_element(tr, AudioElementInfo::new(name, None));
        }
        announce_element(tr, AudioElementInfo::new(audio_staff, None));
        self.staff_map_set(voice, audio_staff);
        if !self.instrument_string.borrow().is_empty() {
            self.set_instrument(tr, self.channel.get(), voice)?;
        }
        // Set initial values (if any) for MIDI controls.
        MidiControlInitializer { performer: tr, audio_staff, channel: self.channel.get() }.announce_control_changes();
        Ok(audio_staff)
    }

    fn get_audio_staff(&self, tr: &'static Translator, voice: &str) -> R<&'static AudioStaff> {
        let channel_mapping = tr.get_property(sym!("midiChannelMapping"));
        if channel_mapping != sym!("instrument") {
            // `staff_map_.begin ()`: the map has more than one entry only
            // if midiChannelMapping changed from `instrument` on the way.
            // Which entry an unordered map puts first is up to the C++
            // library.  With libc++ it is the most recently inserted one,
            // unless its hash collided with that of an older entry; the
            // collisions are not reproduced here.
            if let Some(&(_, staff)) = self.staff_map.borrow().last() {
                return Ok(staff);
            }
        }

        if let Some(staff) = self.staff_map_find(voice) {
            return Ok(staff);
        }
        let single = self.staff_map.borrow().len() == 1;
        if single && let Some(staff) = self.staff_map_find("") {
            self.staff_map_set(voice, staff);
            return Ok(staff);
        }
        self.new_audio_staff(tr, voice)
    }

    fn set_instrument(&self, tr: &'static Translator, channel: i32, voice: &str) -> R<()> {
        let instrument_string = self.instrument_string.borrow().clone();
        let instrument = AudioInstrument::new(&instrument_string);
        instrument.item.channel.set(channel);
        announce_element(tr, AudioElementInfo::new(instrument, None));
        let audio_staff = self.get_audio_staff(tr, voice)?;
        audio_staff.add_audio_item(instrument);
        let drums = apply(lily!("percussion?"), &[intern(&instrument_string)])?;
        audio_staff.percussion.set(to_bool(drums));
        Ok(())
    }

    fn set_instrument_name(&self, tr: &'static Translator, voice: &str) -> R<()> {
        let instrument_name = AudioText::new(AudioTextType::InstrumentName, &self.instrument_string.borrow());
        announce_element(tr, AudioElementInfo::new(instrument_name, None));
        self.get_audio_staff(tr, voice)?.add_audio_item(instrument_name);
        Ok(())
    }

    /// The new instrument, if midiInstrument changed; empty otherwise.
    fn new_instrument_string(&self, tr: &'static Translator) -> String {
        // Mustn't ask Score for instrument: it will return piano!
        let minstr = tr.get_property(sym!("midiInstrument"));
        let Some(minstr) = minstr.as_string() else { return String::new() };
        if minstr == *self.instrument_string.borrow() {
            return String::new();
        }
        *self.instrument_string.borrow_mut() = minstr.clone();
        minstr
    }

    fn get_channel(&self, tr: &'static Translator, instrument: &str) -> i32 {
        let channel_mapping = tr.get_property(sym!("midiChannelMapping"));
        let per_staff = channel_mapping == sym!("staff");
        if per_staff && self.channel.get() >= 0 {
            return self.channel.get();
        }

        let with_channel_map = |f: &mut dyn FnMut(&mut HashMap<String, i32>) -> i32| {
            if channel_mapping != sym!("instrument") {
                f(&mut self.channel_map.borrow_mut())
            } else {
                STATIC_CHANNEL_MAP.with(|map| f(&mut map.borrow_mut()))
            }
        };
        with_channel_map(&mut |channel_map| {
            if let Some(&channel) = channel_map.get(instrument) {
                return channel;
            }

            let mut channel = if per_staff {
                let count = CHANNEL_COUNT.get();
                CHANNEL_COUNT.set(count + 1);
                count
            } else {
                channel_map.len() as i32
            };

            // MIDI players tend to ignore instrument settings on channel
            // 10, the percussion channel.
            if channel % 16 == 9 {
                // Quirks (upstream TODOs): this entry is created for every
                // kind of channel mapping, with the channel number rather
                // than 9, and the channel count is incremented here even
                // if it was not above.
                channel_map.insert("percussion".to_owned(), channel);
                channel += 1;
                CHANNEL_COUNT.set(CHANNEL_COUNT.get() + 1);
            }

            if channel > 15 {
                warn::warning("MIDI channel wrapped around", "");
                warn::warning("remapping modulo 16", "");
                channel %= 16;
            }

            channel_map.insert(instrument.to_owned(), channel);
            channel
        })
    }
}

impl TranslatorImpl for StaffPerformer {
    fn class_name(&self) -> &'static str {
        "Staff_performer"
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

    fn initialize(&self, _tr: &'static Translator) -> R<()> {
        STAFF_PERFORMER_COUNT.set(STAFF_PERFORMER_COUNT.get() + 1);
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let end_mom = tr.now_mom() + Moment::from_value(tr.get_property(sym!("midiSkipOffset")), Moment::ZERO);
        for (_, staff) in self.staff_map.borrow().iter() {
            staff.end_mom.set(end_mom);
        }

        self.staff_map.borrow_mut().clear();
        self.channel_map.borrow_mut().clear();
        if STAFF_PERFORMER_COUNT.get() != 0 {
            STAFF_PERFORMER_COUNT.set(STAFF_PERFORMER_COUNT.get() - 1);
        }
        if STAFF_PERFORMER_COUNT.get() == 0 {
            STATIC_CHANNEL_MAP.with(|map| map.borrow_mut().clear());
            CHANNEL_COUNT.set(0);
        }
        Ok(())
    }

    fn acknowledge_audio_element(&self, tr: &'static Translator, inf: AudioElementInfo) -> R<()> {
        // Map each context (voice) to its own track.
        let mut voice = String::new();
        if let Some(c) = inf.origin_contexts(tr).first()
            && c.is_alias(sym!("Voice"))
        {
            voice = c.id_string();
        }
        let channel_mapping = tr.get_property(sym!("midiChannelMapping"));
        let str = self.new_instrument_string(tr);
        if channel_mapping != sym!("instrument") {
            self.channel.set(self.get_channel(tr, &voice));
        } else if self.channel.get() < 0 && str.is_empty() {
            self.channel.set(self.get_channel(tr, &str));
        }
        if !str.is_empty() {
            if channel_mapping != sym!("voice") {
                self.channel.set(self.get_channel(tr, &str));
            }
            self.set_instrument(tr, self.channel.get(), &voice)?;
            self.set_instrument_name(tr, &voice)?;
        }
        let audio_staff = self.get_audio_staff(tr, &voice)?;
        if let Some(ai) = inf.elem.as_item() {
            ai.item().channel.set(self.channel.get());
            audio_staff.add_audio_item(ai);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Staff_performer", Value::NIL, StaffPerformer::create);
}
