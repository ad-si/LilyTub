//! lily/ottava-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, error, number, sym};

use crate::context::{Context, set_middle_c};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner};
use crate::general::assoc;
use crate::geometry::{DOWN, Direction, LEFT, RIGHT, START, UP};
use crate::grob::{Grob, Item, Spanner};
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::scm::to_i32;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners, warn};

pub struct OttavaSpannerEngraver {
    ottava_ev: Cell<Option<&'static Prob>>,
    ottavation: Cell<Value>,
    note_col: Cell<Option<Item>>,
    last_note_col: Cell<Option<Item>>,
    acked_trill: Cell<bool>,
    span: Cell<Option<Spanner>>,
    finished: Cell<Option<Spanner>>,
}

impl OttavaSpannerEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(OttavaSpannerEngraver {
            ottava_ev: Cell::new(None),
            ottavation: Cell::new(Value::NIL),
            note_col: Cell::new(None),
            last_note_col: Cell::new(None),
            acked_trill: Cell::new(false),
            span: Cell::new(None),
            finished: Cell::new(None),
        }))
    }

    fn listen_ottava(&self, tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.ottavation.set(ev.get_property(sym!("ottava-number")));
        let offset = Value::int((-7 * to_i32(self.ottavation.get())) as i64);
        tr.context().set_property(sym!("middleCOffset"), offset)?;
        set_middle_c(tr.context())?;
        self.ottava_ev.set(Some(ev));
        Ok(())
    }

    fn create_spanner(&self, tr: &'static Translator) -> R<()> {
        let span = make_spanner(tr, "OttavaBracket", self.ottava_ev.get().map_or(Value::NIL, |ev| ev.value()))?;
        self.span.set(Some(span));

        // Respect user tweaks.
        if span.get_property_data(sym!("text")).is_nil() {
            let mut ott = tr.get_property(sym!("ottavation"));
            if ott.is_nil() {
                let markups = tr.get_property(sym!("ottavationMarkups"));
                // `ly_assoc_get (ottavation_, markups, SCM_EOL)`
                ott = if markups.list_len().is_some() {
                    assoc(self.ottavation.get(), markups).and_then(|h| h.as_pair()).map_or(Value::NIL, |h| h.cdr())
                } else {
                    Value::NIL
                };
                if ott.is_nil() {
                    warn::warning(&format!("Could not find ottavation markup for {} octaves up.", to_i32(self.ottavation.get())), "");
                    ott = Value::str("");
                }
            }
            span.set_property(sym!("text"), ott)?;
        }

        if span.get_property_data(sym!("direction")).is_nil() {
            let offset = tr.get_property(sym!("middleCOffset")).as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
            let d = if offset > 0 { DOWN } else { UP };
            span.set_property(sym!("direction"), d.to_value())?;
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let it = info.item_arg()?;
        if let Some(span) = self.span.get() {
            side_position_interface::add_support(span.grob(), it.grob())?;
            if span.get_bound(LEFT)?.is_none() {
                span.set_bound(LEFT, it.grob())?;
            }
            self.note_col.set(Some(it));
        }
        Ok(())
    }

    fn acknowledge_percent_repeat(&self, _tr: &'static Translator, _info: GrobInfo) -> R<()> {
        // A percent repeat disqualifies a preceding note from use as the
        // right bound of the ottava bracket.
        self.last_note_col.set(None);
        Ok(())
    }

    fn acknowledge_trill_spanner(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        info.spanner_arg()?;
        self.acked_trill.set(true);
        Ok(())
    }

    fn typeset_all(&self, tr: &'static Translator) -> R<()> {
        if let Some(finished) = self.finished.get() {
            if finished.get_bound(LEFT)?.is_some() {
                if finished.get_bound(RIGHT)?.is_none() {
                    // Usually, end the bracket just after the last note head.
                    let col = match self.last_note_col.get() {
                        Some(col) => Some(col),
                        None => Item::unsmob(tr.get_property(sym!("currentCommandColumn"))),
                    };
                    // Upstream passes the column on without checking it.
                    let Some(col) = col else {
                        return error::misc("Ottava_spanner_engraver::typeset_all", "no column to end the ottava bracket at", &[]);
                    };
                    finished.set_bound(RIGHT, col.grob())?;
                }
            } else {
                finished.suicide();
            }
            self.finished.set(None);
            self.last_note_col.set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(OttavaSpannerEngraver, "Ottava_spanner_engraver";
        "ottava" => listen_ottava,
    )
}

impl TranslatorImpl for OttavaSpannerEngraver {
    fn class_name(&self) -> &'static str {
        "Ottava_spanner_engraver"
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
        let table = engraver_acknowledgers!(OttavaSpannerEngraver, "Ottava_spanner_engraver";
            "note_column" => acknowledge_note_column,
            "percent_repeat" => acknowledge_percent_repeat,
            "trill_spanner" => acknowledge_trill_spanner,
        );
        lookup_acknowledger(table, sym)
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("ottavaStartNow"), Value::NIL)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.ottava_ev.get().is_some() {
            self.finished.set(self.span.get());
            self.span.set(None);

            let ottavation = self.ottavation.get();
            if !number::is_number(ottavation) {
                // `scm_zero_p`
                return error::wrong_type("zero?", 1, ottavation);
            }
            if !number::is_zero(ottavation) {
                tr.context().set_property(sym!("ottavaStartNow"), Value::TRUE)?;
                self.create_spanner(tr)?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        // The head of a trilled note that is notated with a wavy line is not
        // eligible for use as the right bound of an ottava bracket.
        if self.acked_trill.get() {
            self.note_col.set(None);
        }

        if let Some(span) = self.span.get()
            && span.get_bound(LEFT)?.is_none()
        {
            // Upstream passes the column on without checking it.
            let Some(e) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) else {
                return error::misc("Ottava_spanner_engraver::stop_translation_timestep", "no musical column", &[]);
            };
            span.set_bound(LEFT, e)?;
        }

        self.typeset_all(tr)?;

        self.acked_trill.set(false);
        self.ottava_ev.set(None);
        if let Some(note_col) = self.note_col.get() {
            self.last_note_col.set(Some(note_col));
            self.note_col.set(None);
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.typeset_all(tr)?;
        if let Some(span) = self.span.get() {
            self.finished.set(Some(span));
        }
        self.typeset_all(tr)
    }
}

pub(crate) fn init() {
    add_translator("Ottava_spanner_engraver", listeners(), OttavaSpannerEngraver::create);
}
