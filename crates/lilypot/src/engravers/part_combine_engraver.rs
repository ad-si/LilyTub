//! lily/part-combine-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::font::text_interface;
use crate::geometry::{Direction, START};
use crate::grob::Item;
use crate::layout::side_position_interface;
use crate::prob::{Prob, assign_event_once};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

pub struct PartCombineEngraver {
    text: Cell<Option<Item>>,
    /// Event happened at this moment.
    new_event: Cell<Option<&'static Prob>>,
    /// Whether a note event was heard at this moment
    /// (`Boolean_event_listener note_listener_`).
    note_heard: Cell<bool>,
    /// Event possibly from an earlier moment waiting to create a text.
    waiting_event: Cell<Option<&'static Prob>>,
}

impl PartCombineEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PartCombineEngraver {
            text: Cell::new(None),
            new_event: Cell::new(None),
            note_heard: Cell::new(false),
            waiting_event: Cell::new(None),
        }))
    }

    fn listen_part_combine(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.new_event, ev);
        // If two events occur at the same moment, discard the second as the
        // warning indicates:
        self.waiting_event.set(self.new_event.get());
        Ok(())
    }

    fn listen_note(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.note_heard.set(true);
        Ok(())
    }

    fn create_item(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        let what = ev.get_property(sym!("part-combine-status"));
        let mut text = Value::NIL;
        if what == sym!("solo1") {
            text = tr.get_property(sym!("soloText"));
        } else if what == sym!("solo2") {
            text = tr.get_property(sym!("soloIIText"));
        } else if what == sym!("unisono") {
            text = tr.get_property(sym!("aDueText"));
        }

        if text_interface::is_markup(text)? {
            let item = make_item(tr, "CombineTextScript", ev.value())?;
            self.text.set(Some(item));
            item.set_property(sym!("text"), text)?;
        }
        Ok(())
    }

    fn acknowledge_note_head(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        if let Some(text) = self.text.get() {
            let t = text.grob();
            side_position_interface::add_support(t, i.grob())?;
            if side_position_interface::is_on_x_axis(t)? && t.get_y_parent().is_none() {
                t.set_y_parent(Some(i.grob()));
            }
        }
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, i: GrobInfo) -> R<()> {
        if let Some(text) = self.text.get() {
            side_position_interface::add_support(text.grob(), i.grob())?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PartCombineEngraver, "Part_combine_engraver";
        "part_combine" => listen_part_combine,
        "note" => listen_note,
    )
}

impl TranslatorImpl for PartCombineEngraver {
    fn class_name(&self) -> &'static str {
        "Part_combine_engraver"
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
        let table = engraver_acknowledgers!(PartCombineEngraver, "Part_combine_engraver";
            "note_head" => acknowledge_note_head,
            "stem" => acknowledge_stem,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(waiting_event) = self.waiting_event.get()
            && to_bool(tr.get_property(sym!("printPartCombineTexts")))
            && (self.note_heard.get() || !to_bool(tr.get_property(sym!("partCombineTextsOnNote"))))
        {
            self.create_item(tr, waiting_event)?;
            self.waiting_event.set(None);
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.text.set(None);
        self.new_event.set(None);
        self.note_heard.set(false);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Part_combine_engraver", listeners(), PartCombineEngraver::create);
}
