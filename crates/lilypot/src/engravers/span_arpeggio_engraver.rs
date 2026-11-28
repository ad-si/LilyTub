//! lily/span-arpeggio-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, intern, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, extract_grob_set, pointer_group_interface};
use crate::layout::separation_item;
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorImpl, add_translator};

struct ChordOnsetInfo {
    item_name: &'static str,
    connect_property_name: &'static str,
    items: RefCell<Vec<Item>>,
    span_item: Cell<Option<Item>>,
}

impl ChordOnsetInfo {
    fn new(item_name: &'static str, connect_property_name: &'static str) -> ChordOnsetInfo {
        ChordOnsetInfo { item_name, connect_property_name, items: RefCell::new(Vec::new()), span_item: Cell::new(None) }
    }
}

/// Makes arpeggios that span multiple staves: catches arpeggios, and
/// spans a span arpeggio over them if there are at least two.
pub struct SpanArpeggioEngraver {
    arpeggio: ChordOnsetInfo,
    bracket: ChordOnsetInfo,
    slur: ChordOnsetInfo,
    note_columns: RefCell<Vec<&'static Grob>>,
}

impl SpanArpeggioEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SpanArpeggioEngraver {
            arpeggio: ChordOnsetInfo::new("Arpeggio", "connectArpeggios"),
            bracket: ChordOnsetInfo::new("ChordBracket", "connectChordBrackets"),
            slur: ChordOnsetInfo::new("ChordSlur", "connectChordSlurs"),
            note_columns: RefCell::new(Vec::new()),
        }))
    }

    fn infos(&self) -> [&ChordOnsetInfo; 3] {
        [&self.arpeggio, &self.bracket, &self.slur]
    }

    fn acknowledge_arpeggio(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.arpeggio.items.borrow_mut().push(info.item_arg()?);
        Ok(())
    }

    fn acknowledge_chord_bracket(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.bracket.items.borrow_mut().push(info.item_arg()?);
        Ok(())
    }

    fn acknowledge_chord_slur(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.slur.items.borrow_mut().push(info.item_arg()?);
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.note_columns.borrow_mut().push(info.item_arg()?.grob());
        Ok(())
    }
}

impl TranslatorImpl for SpanArpeggioEngraver {
    fn class_name(&self) -> &'static str {
        "Span_arpeggio_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(SpanArpeggioEngraver, "Span_arpeggio_engraver";
            "arpeggio" => acknowledge_arpeggio,
            "chord_bracket" => acknowledge_chord_bracket,
            "chord_slur" => acknowledge_chord_slur,
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        for info in self.infos() {
            // connectArpeggios is slightly brusque; a grob property of the
            // caught arpeggios would allow connected and unconnected ones
            // in one piano staff.
            if info.span_item.get().is_none()
                && info.items.borrow().len() > 1
                && to_bool(tr.get_property(intern(info.connect_property_name)))
            {
                info.span_item.set(Some(make_item(tr, info.item_name, Value::NIL)?));
            }

            if let Some(span_item) = info.span_item.get() {
                let note_columns: Vec<&'static Grob> = self.note_columns.borrow().clone();
                for col in note_columns {
                    separation_item::add_conditional_item(col, span_item.grob())?;
                }
                self.note_columns.borrow_mut().clear();
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        for info in self.infos() {
            if let Some(span_item) = info.span_item.get() {
                // This is done very late, to catch extra side-position
                // support like accidentals as well.
                let items: Vec<Item> = info.items.borrow().clone();
                for item in &items {
                    let stems = extract_grob_set(Some(item.grob()), sym!("stems"))?;
                    for stem in stems {
                        pointer_group_interface::add_grob(span_item.grob(), sym!("stems"), stem)?;
                    }

                    let sses = extract_grob_set(Some(item.grob()), sym!("side-support-elements"))?;
                    for sse in sses {
                        pointer_group_interface::add_grob(span_item.grob(), sym!("side-support-elements"), sse)?;
                    }

                    // The children cannot be killed, since the previous
                    // note must not bump into the span arpeggio; so they
                    // are made transparent.
                    item.set_object(sym!("vertically-spanning-surrogate"), span_item.self_scm());
                    item.set_property(sym!("transparent"), Value::TRUE)?;
                }

                let first = items.first().expect("a span item is made for at least two items of its time step");
                span_item.set_y_parent(first.get_y_parent());
                info.span_item.set(None);
            }
        }

        self.arpeggio.items.borrow_mut().clear();
        self.bracket.items.borrow_mut().clear();
        self.slur.items.borrow_mut().clear();
        self.note_columns.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Span_arpeggio_engraver", Value::NIL, SpanArpeggioEngraver::create);
}
