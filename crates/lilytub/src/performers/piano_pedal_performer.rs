//! Performs piano pedals (lily/piano-pedal-performer.cc).

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::geometry::{CENTER, Direction, START, STOP};
use crate::midi::audio::{AudioPianoPedal, NUM_PEDAL_TYPES, PedalType};
use crate::performer::{AudioElementInfo, announce_element};
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

#[derive(Default)]
struct PedalInfo {
    start_event: Cell<Option<&'static Prob>>,
    /// The START and the STOP event of the time step.
    event_drul: [Cell<Option<&'static Prob>>; 2],
}

impl PedalInfo {
    fn event(&self, d: Direction) -> &Cell<Option<&'static Prob>> {
        &self.event_drul[usize::from(d > CENTER)]
    }
}

#[derive(Default)]
pub struct PianoPedalPerformer {
    /// Indexed like `PedalType::ALL`.
    info_alist: [PedalInfo; NUM_PEDAL_TYPES],
}

impl PianoPedalPerformer {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PianoPedalPerformer::default()))
    }

    fn listen(&self, type_: PedalType, r: &'static Prob) {
        let d = Direction::from_value(r.get_property(sym!("span-direction")));
        // Upstream asserts that the direction is set.
        if d != CENTER {
            self.info_alist[type_ as usize].event(d).set(Some(r));
        }
    }

    fn listen_sostenuto(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        self.listen(PedalType::Sostenuto, r);
        Ok(())
    }

    fn listen_sustain(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        self.listen(PedalType::Sustain, r);
        Ok(())
    }

    fn listen_una_corda(&self, _tr: &'static Translator, r: &'static Prob) -> R<()> {
        self.listen(PedalType::UnaCorda, r);
        Ok(())
    }
}

impl TranslatorImpl for PianoPedalPerformer {
    fn class_name(&self) -> &'static str {
        "Piano_pedal_performer"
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
    fn listener_list(&self) -> Value {
        listeners()
    }

    fn initialize(&self, _tr: &'static Translator) -> R<()> {
        for p in &self.info_alist {
            p.event(START).set(None);
            p.event(STOP).set(None);
            p.start_event.set(None);
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        for (p, type_) in self.info_alist.iter().zip(PedalType::ALL) {
            if let Some(stop) = p.event(STOP).get() {
                if p.start_event.get().is_none() {
                    stop.warning("cannot find start of piano pedal");
                } else {
                    let a = AudioPianoPedal::new(type_, STOP);
                    announce_element(tr, AudioElementInfo::new(a, Some(stop)));
                }
                p.start_event.set(None);
            }

            if let Some(start) = p.event(START).get() {
                p.start_event.set(Some(start));
                let a = AudioPianoPedal::new(type_, START);
                announce_element(tr, AudioElementInfo::new(a, Some(start)));
            }
            p.event(START).set(None);
            p.event(STOP).set(None);
        }
        Ok(())
    }

    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        for p in &self.info_alist {
            p.event(STOP).set(None);
            p.event(START).set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PianoPedalPerformer, "Piano_pedal_performer";
        "sostenuto" => listen_sostenuto,
        "sustain" => listen_sustain,
        "una_corda" => listen_una_corda,
    )
}

pub(crate) fn init() {
    add_translator("Piano_pedal_performer", listeners(), PianoPedalPerformer::create);
}
