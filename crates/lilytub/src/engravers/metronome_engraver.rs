//! lily/metronome-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, equal, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, grob_list_to_grob_array};
use crate::prob::{Prob, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct MetronomeMarkEngraver {
    text: Cell<Option<Item>>,
    support: Cell<Option<&'static Grob>>,
    bar: Cell<Option<&'static Grob>>,
    tempo_ev: Cell<Option<&'static Prob>>,
}

fn safe_is_member(scm: Value, lst: Value) -> bool {
    lst.list_len().is_some() && lst.iter().any(|e| equal(e, scm))
}

impl MetronomeMarkEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(MetronomeMarkEngraver {
            text: Cell::new(None),
            support: Cell::new(None),
            bar: Cell::new(None),
            tempo_ev: Cell::new(None),
        }))
    }

    fn listen_tempo_change(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.tempo_ev, ev);
        Ok(())
    }

    fn acknowledge_break_aligned(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let g = info.item_arg()?.grob();
        let text = self.text.get();
        if text.is_some() && g.get_property(sym!("break-align-symbol"))? == sym!("staff-bar") {
            self.bar.set(Some(g));
        } else if let Some(text) = text
            && self.support.get().is_none()
            && safe_is_member(g.get_property(sym!("break-align-symbol"))?, text.get_property(sym!("break-align-symbols"))?)
        {
            self.support.set(Some(g));
            text.set_x_parent(Some(g));
        }

        if self.bar.get().is_some() || self.support.get().is_some() {
            // The bar and the support are only set while there is a mark.
            self.text.get().expect("metronome mark").set_property(sym!("non-musical"), Value::TRUE)?;
        }
        Ok(())
    }

    fn acknowledge_break_alignment(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let g = info.item_arg()?.grob();
        if let Some(text) = self.text.get()
            && self.support.get().is_some()
        {
            text.set_x_parent(Some(g));
        }
        Ok(())
    }

    fn acknowledge_grob(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let g = info.grob();
        if let Some(text) = self.text.get() {
            let mut s = text.get_property(sym!("non-break-align-symbols"))?;
            while let Some(p) = s.as_pair() {
                if g.internal_has_interface(p.car()) {
                    text.set_x_parent(Some(g));
                }
                s = p.cdr();
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(MetronomeMarkEngraver, "Metronome_mark_engraver";
        "tempo_change" => listen_tempo_change,
    )
}

impl TranslatorImpl for MetronomeMarkEngraver {
    fn class_name(&self) -> &'static str {
        "Metronome_mark_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(MetronomeMarkEngraver, "Metronome_mark_engraver";
            "break_aligned" => acknowledge_break_aligned,
            "break_alignment" => acknowledge_break_alignment,
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(text) = self.text.get() {
            if let Some(bar) = self.bar.get()
                && text.get_x_parent().is_some_and(|p| p.internal_has_interface(sym!("multi-measure-rest-interface")))
            {
                text.set_x_parent(Some(bar));
            } else if self.support.get().is_none() {
                // Gardner Read "Music Notation", p.278: Align the metronome
                // mark over the time signature (or the first notational
                // element of the measure if no time signature is present in
                // that measure).
                if let Some(mc) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) {
                    text.set_x_parent(Some(mc));
                } else if let Some(cc) = Grob::unsmob(tr.get_property(sym!("currentCommandColumn"))) {
                    text.set_x_parent(Some(cc));
                }
            }
            text.set_object(sym!("side-support-elements"), grob_list_to_grob_array(tr.get_property(sym!("stavesFound"))));
            self.text.set(None);
            self.support.set(None);
            self.bar.set(None);
            self.tempo_ev.set(None);
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(tempo_ev) = self.tempo_ev.get() {
            let text = make_item(tr, "MetronomeMark", tempo_ev.value())?;
            self.text.set(Some(text));
            let proc = tr.get_property(sym!("metronomeMarkFormatter"));
            let result = apply(proc, &[tempo_ev.value(), tr.context().value()])?;
            text.set_property(sym!("text"), result)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Metronome_mark_engraver", listeners(), MetronomeMarkEngraver::create);
}
