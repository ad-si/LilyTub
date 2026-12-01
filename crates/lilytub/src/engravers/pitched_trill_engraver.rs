//! lily/pitched-trill-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, number, sym};

use crate::context::{Context, measure_number};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::engraver_acknowledgers;
use crate::general::assoc;
use crate::geometry::{Direction, START};
use crate::grob::{Grob, Item, pointer_group_interface};
use crate::layout::{axis_group_interface, side_position_interface};
use crate::pitch::Pitch;
use crate::prob::Prob;
use crate::rational::Rational;
use crate::scm::{from_rational, is_rational, to_bool, to_i32, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::warn;

pub struct PitchedTrillEngraver {
    trill_head: Cell<Option<Item>>,
    trill_group: Cell<Option<Item>>,
    trill_accidental: Cell<Option<Item>>,
    trill_parentheses: Cell<Option<Item>>,
    heads: RefCell<Vec<&'static Grob>>,
}

impl PitchedTrillEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PitchedTrillEngraver {
            trill_head: Cell::new(None),
            trill_group: Cell::new(None),
            trill_accidental: Cell::new(None),
            trill_parentheses: Cell::new(None),
            heads: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_dots(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.heads.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.heads.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_flag(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.heads.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_note_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.heads.borrow_mut().push(info.grob());
        Ok(())
    }

    fn acknowledge_trill_spanner(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        if let Some(ev) = info.event_cause()?
            && ev.in_event_class(sym!("trill-span-event"))
            && Direction::from_value(ev.get_property(sym!("span-direction"))) == START
            && let Some(p) = ev.get_property(sym!("pitch")).downcast::<Pitch>()
        {
            self.make_trill(tr, ev, p)?;
        }
        Ok(())
    }

    fn make_trill(&self, tr: &'static Translator, ev: &'static Prob, p: &Pitch) -> R<()> {
        let keysig = tr.get_property(sym!("localAlterations"));

        let key = Value::cons(Value::int(p.octave() as i64), Value::int(p.notename() as i64));

        let bn = measure_number(tr.context());

        let mut handle = assoc(key, keysig);
        if let Some(h) = handle {
            let barnum = h.cdr()?.cdr()?.car()?;
            let same_bar = bn == barnum.as_fixnum().and_then(|n| i32::try_from(n).ok()).unwrap_or(0);
            let alter = h.cdr()?.car()?;
            let same_alt = p.alteration() == if is_rational(alter) { to_rational(alter) } else { Rational::ZERO };

            if !same_bar || !same_alt {
                handle = None;
            }
        }

        let print_acc = handle.is_none() || p.alteration() == Rational::ZERO || to_bool(ev.get_property(sym!("force-accidental")));

        if self.trill_head.get().is_some() {
            warn::programming_error("already have a trill head.", "");
            self.trill_head.set(None);
        }

        let trill_head = make_item(tr, "TrillPitchHead", ev.value())?;
        self.trill_head.set(Some(trill_head));
        let c0scm = tr.get_property(sym!("middleCPosition"));

        let c0 = if number::is_number(c0scm) { to_i32(c0scm) } else { 0 };

        trill_head.set_property(sym!("staff-position"), Value::int((p.steps() + c0) as i64))?;

        let trill_group = make_item(tr, "TrillPitchGroup", ev.value())?;
        self.trill_group.set(Some(trill_group));

        axis_group_interface::add_element(trill_group.grob(), trill_head.grob())?;

        if print_acc {
            let trill_accidental = make_item(tr, "TrillPitchAccidental", ev.value())?;
            self.trill_accidental.set(Some(trill_accidental));

            // fixme upstream: naming -> alterations
            trill_accidental.set_property(sym!("alteration"), from_rational(p.alteration())?)?;
            side_position_interface::add_support(trill_accidental.grob(), trill_head.grob())?;

            trill_head.set_object(sym!("accidental-grob"), trill_accidental.self_scm());
            trill_accidental.set_y_parent(Some(trill_head.grob()));
            axis_group_interface::add_element(trill_group.grob(), trill_accidental.grob())?;
        }

        let trill_parentheses = make_item(tr, "TrillPitchParentheses", trill_head.self_scm())?;
        self.trill_parentheses.set(Some(trill_parentheses));
        pointer_group_interface::add_grob(trill_parentheses.grob(), sym!("elements"), trill_head.grob())?;
        trill_parentheses.set_x_parent(Some(trill_head.grob()));
        trill_parentheses.set_y_parent(Some(trill_head.grob()));
        axis_group_interface::add_element(trill_group.grob(), trill_parentheses.grob())?;
        Ok(())
    }
}

impl TranslatorImpl for PitchedTrillEngraver {
    fn class_name(&self) -> &'static str {
        "Pitched_trill_engraver"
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
        let table = engraver_acknowledgers!(PitchedTrillEngraver, "Pitched_trill_engraver";
            "note_head" => acknowledge_note_head,
            "dots" => acknowledge_dots,
            "stem" => acknowledge_stem,
            "flag" => acknowledge_flag,
            "trill_spanner" => acknowledge_trill_spanner,
        );
        lookup_acknowledger(table, sym)
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        if let Some(trill_group) = self.trill_group.get() {
            let heads: Vec<&'static Grob> = self.heads.borrow().clone();
            for head in heads {
                side_position_interface::add_support(trill_group.grob(), head)?;
            }
        }

        self.heads.borrow_mut().clear();
        self.trill_head.set(None);
        self.trill_group.set(None);
        self.trill_accidental.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Pitched_trill_engraver", Value::NIL, PitchedTrillEngraver::create);
}
