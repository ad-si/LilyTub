//! lily/grob-pq-engraver.cc

use std::any::Any;
use std::cell::RefCell;
use std::cmp::Ordering;

use lilypot_scheme::{R, Value, prim, sym};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, START};
use crate::grob::Grob;
use crate::moment::Moment;
use crate::scm::type_error;
use crate::translator::{Translator, TranslatorImpl, add_translator, get_event_length_at};

#[derive(Clone, Copy)]
struct GrobPqEntry {
    grob: &'static Grob,
    end: Moment,
}

pub struct GrobPqEngraver {
    started_now: RefCell<Vec<GrobPqEntry>>,
}

/// The end moment of a `busyGrobs` entry, which upstream dereferences
/// without checking.
fn entry_end(subr: &str, pos: usize, entry: Value) -> R<Moment> {
    match entry.car()?.downcast::<Moment>() {
        Some(m) => Ok(*m),
        None => type_error(subr, pos, entry, "Moment"),
    }
}

/// `ly:grob-pq<?`.
fn grob_pq_less(a: Value, b: Value) -> R<bool> {
    Ok(entry_end("ly_grob_pq_less_p", 1, a)?.compare(entry_end("ly_grob_pq_less_p", 2, b)?) == Ordering::Less)
}

/// `scm_merge_x (alist, blist, ly_grob_pq_less_p_proc)`: merges two sorted
/// lists by relinking their cells; of equal elements those of `alist` come
/// first.
fn merge_x(mut alist: Value, mut blist: Value) -> R {
    if alist.is_nil() {
        return Ok(blist);
    } else if blist.is_nil() {
        return Ok(alist);
    }
    let (Some(mut alen), Some(mut blen)) = (alist.list_len(), blist.list_len()) else {
        let (pos, bad) = if alist.list_len().is_none() { (1, alist) } else { (2, blist) };
        return lilypot_scheme::error::wrong_type("merge!", pos, bad);
    };
    // Both lists are proper and not empty here.
    let pair = |v: Value| v.as_pair().expect("a pair of a proper list");

    let build;
    if grob_pq_less(pair(blist).car(), pair(alist).car())? {
        build = blist;
        blist = pair(blist).cdr();
        blen -= 1;
    } else {
        build = alist;
        alist = pair(alist).cdr();
        alen -= 1;
    }
    let mut last = pair(build);
    while alen > 0 && blen > 0 {
        if grob_pq_less(pair(blist).car(), pair(alist).car())? {
            last.set_cdr(blist);
            blist = pair(blist).cdr();
            blen -= 1;
        } else {
            last.set_cdr(alist);
            alist = pair(alist).cdr();
            alen -= 1;
        }
        last = pair(last.cdr());
    }
    if alen > 0 && blen == 0 {
        last.set_cdr(alist);
    } else if alen == 0 && blen > 0 {
        last.set_cdr(blist);
    }
    Ok(build)
}

impl GrobPqEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(GrobPqEngraver { started_now: RefCell::new(Vec::new()) }))
    }

    fn acknowledge_grob(&self, tr: &'static Translator, gi: GrobInfo) -> R<()> {
        if let Some(ev) = gi.event_cause()?
            && !gi.grob().internal_has_interface(sym!("multi-measure-interface"))
        {
            let now = tr.now_mom();
            let len = get_event_length_at(ev, now);

            if !len.is_zero() {
                self.started_now.borrow_mut().push(GrobPqEntry { grob: gi.grob(), end: now + len });
            }
        }
        Ok(())
    }
}

impl TranslatorImpl for GrobPqEngraver {
    fn class_name(&self) -> &'static str {
        "Grob_pq_engraver"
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
        let table = engraver_acknowledgers!(GrobPqEngraver, "Grob_pq_engraver";
            "grob" => acknowledge_grob,
        );
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("busyGrobs"), Value::NIL)
    }

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        let mut started_now: Vec<GrobPqEntry> = std::mem::take(&mut *self.started_now.borrow_mut());
        cxx_sort::sort_by_less(&mut started_now, |a, b| a.end.compare(b.end) == std::cmp::Ordering::Less);
        let lst = Value::list_from_iter(started_now.iter().map(|entry| Value::cons(entry.end.to_value(), entry.grob.self_scm())));

        let busy = tr.get_property(sym!("busyGrobs"));
        let busy = merge_x(lst, busy)?;
        tr.context().set_property(sym!("busyGrobs"), busy)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        // Upstream walks over the grobs ending now and does nothing with
        // the result; only the checks of the entries remain.
        let now = tr.now_mom();
        let mut busy = tr.get_property(sym!("busyGrobs"));
        while let Some(p) = busy.as_pair() {
            if entry_end("Grob_pq_engraver::stop_translation_timestep", 1, p.car())?.compare(now) != Ordering::Equal {
                break;
            }
            busy = p.cdr();
        }
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        let now = tr.now_mom();

        let start_busy = tr.get_property(sym!("busyGrobs"));
        let mut busy = start_busy;
        while let Some(p) = busy.as_pair() {
            if entry_end("Grob_pq_engraver::start_translation_timestep", 1, p.car())?.compare(now) != Ordering::Less {
                break;
            }
            // The grob-pq-engraver is not water tight, and stuff like
            // tupletSpannerDuration confuses it.
            busy = p.cdr();
        }

        if start_busy != busy {
            tr.context().set_property(sym!("busyGrobs"), busy)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    prim!("ly:grob-pq<?", 2, 0, false, |a| Ok(Value::bool(grob_pq_less(a[0], a[1])?)));
    add_translator("Grob_pq_engraver", Value::NIL, GrobPqEngraver::create);
}
