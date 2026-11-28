//! lily/arpeggio-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::geometry::{Direction, START};
use crate::grob::{Item, pointer_group_interface};
use crate::layout::{separation_item, side_position_interface};
use crate::prob::{Prob, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

#[derive(Clone, Copy)]
enum ArpeggioType {
    NonArpeggiated,
    Slurred,
    Arpeggiated,
}

pub struct ArpeggioEngraver {
    arpeggio: Cell<Option<Item>>,
    arpeggio_event: Cell<Option<&'static Prob>>,
    arpeggio_type: Cell<ArpeggioType>,
}

impl ArpeggioEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ArpeggioEngraver {
            arpeggio: Cell::new(None),
            arpeggio_event: Cell::new(None),
            arpeggio_type: Cell::new(ArpeggioType::NonArpeggiated),
        }))
    }

    fn listen_arpeggio(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if assign_event_once(&self.arpeggio_event, ev) {
            self.arpeggio_type.set(ArpeggioType::Arpeggiated);
        }
        Ok(())
    }

    fn listen_chord_slur(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if assign_event_once(&self.arpeggio_event, ev) {
            self.arpeggio_type.set(ArpeggioType::Slurred);
        }
        Ok(())
    }

    fn listen_non_arpeggiato(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        if assign_event_once(&self.arpeggio_event, ev) {
            self.arpeggio_type.set(ArpeggioType::NonArpeggiated);
        }
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(arpeggio) = self.arpeggio.get() {
            if arpeggio.get_y_parent().is_none() {
                arpeggio.set_y_parent(Some(info.grob()));
            }
            pointer_group_interface::add_grob(arpeggio.grob(), sym!("stems"), info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(arpeggio) = self.arpeggio.get() {
            // Local key items (accidentals) cannot be caught from the Voice
            // context, see Local_key_engraver.
            side_position_interface::add_support(arpeggio.grob(), info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let column = info.item_arg()?;
        if let Some(arpeggio) = self.arpeggio.get() {
            separation_item::add_conditional_item(column.grob(), arpeggio.grob())?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(ArpeggioEngraver, "Arpeggio_engraver";
        "arpeggio" => listen_arpeggio,
        "chord_slur" => listen_chord_slur,
        "non_arpeggiato" => listen_non_arpeggiato,
    )
}

impl TranslatorImpl for ArpeggioEngraver {
    fn class_name(&self) -> &'static str {
        "Arpeggio_engraver"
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
        let table = engraver_acknowledgers!(ArpeggioEngraver, "Arpeggio_engraver";
            "stem" => acknowledge_stem,
            "rhythmic_head" => acknowledge_rhythmic_head,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(ev) = self.arpeggio_event.get() {
            let item_name = match self.arpeggio_type.get() {
                ArpeggioType::NonArpeggiated => "ChordBracket",
                ArpeggioType::Slurred => "ChordSlur",
                ArpeggioType::Arpeggiated => "Arpeggio",
            };
            self.arpeggio.set(Some(make_item(tr, item_name, ev.value())?));
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.arpeggio.set(None);
        self.arpeggio_event.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Arpeggio_engraver", listeners(), ArpeggioEngraver::create);
}
