//! Grob arrays stored in object properties
//! (lily/pointer-group-interface.cc, lily/pointer-group-interface-scheme.cc).
//!
//! Upstream's `Pointer_group_interface::f (...)` is `pointer_group_interface::f (...)`
//! here, and the `extract_grob_set` / `extract_item_set` /
//! `extract_spanner_set` macros are the functions of the same names.

use lilytub_scheme::{R, Value, prim};

use crate::scm::{assert_smob, assert_type, type_error};

use super::grob_array::{GrobArray, GrobSet, ly_scm2link_array_shared};
use super::{Grob, Item, Spanner};

pub fn count(me: &Grob, sym: Value) -> R<usize> {
    Ok(GrobArray::unsmob(me.get_object(sym)?).map_or(0, GrobArray::size))
}

/// `add_grob (Grob *, SCM nm, SCM x)`.  Upstream adds a null pointer to
/// the array if `p` is no grob; that is an error here.
pub fn add_grob_scm(me: &Grob, sym: Value, p: Value) -> R<()> {
    match Grob::unsmob(p) {
        Some(grob) => add_grob(me, sym, grob),
        None => type_error("Pointer_group_interface::add_grob", 3, p, "Grob"),
    }
}

pub fn set_ordered(me: &Grob, sym: Value, ordered: bool) -> R<()> {
    get_grob_array(me, sym)?.set_ordered(ordered);
    Ok(())
}

/// The grob array in `sym`, created if there is none yet.
pub fn get_grob_array(me: &Grob, sym: Value) -> R<&'static GrobArray> {
    let scm_arr = me.get_object(sym)?;
    Ok(match GrobArray::unsmob(scm_arr) {
        Some(arr) => arr,
        None => {
            let arr = GrobArray::new();
            me.set_object(sym, arr.self_scm());
            arr
        }
    })
}

pub fn find_grob(me: &Grob, sym: Value, pred: impl Fn(&Grob) -> bool) -> R<Option<&'static Grob>> {
    let arr = get_grob_array(me, sym)?;
    for i in 0..arr.size() {
        if pred(arr.grob(i)) {
            return Ok(Some(arr.grob(i)));
        }
    }
    Ok(None)
}

pub fn add_grob(me: &Grob, sym: Value, p: &'static Grob) -> R<()> {
    get_grob_array(me, sym)?.add(p);
    Ok(())
}

pub fn add_unordered_grob(me: &Grob, sym: Value, p: &'static Grob) -> R<()> {
    let arr = get_grob_array(me, sym)?;
    arr.add(p);
    arr.set_ordered(false);
    Ok(())
}

/// `internal_extract_grob_array` (`extract_grob_set`, `extract_grob_array`):
/// the grobs in the grob array `symbol` of `elt`; none if there is no such
/// array or no grob.
///
/// The result shares the array's contents (copied only if the array changes
/// while the result is alive), as upstream's macro binds a reference.
pub fn extract_grob_set(elt: Option<&Grob>, symbol: Value) -> R<GrobSet> {
    match elt {
        Some(g) => Ok(ly_scm2link_array_shared(g.get_object(symbol)?)),
        None => Ok(GrobSet::default()),
    }
}

/// `internal_extract_grob_subtype_array<Item>` (`extract_item_set`).
pub fn extract_item_set(elt: &Grob, symbol: Value) -> R<Vec<Item>> {
    let mut result = Vec::new();
    if let Some(ga) = GrobArray::unsmob(elt.get_object(symbol)?) {
        for grob in ga.array() {
            match grob.as_item() {
                Some(item) => result.push(item),
                None => grob.programming_error("unexpected grob subtype in grob array"),
            }
        }
    }
    Ok(result)
}

/// `internal_extract_grob_subtype_array<Spanner>` (`extract_spanner_set`).
pub fn extract_spanner_set(elt: &Grob, symbol: Value) -> R<Vec<Spanner>> {
    let mut result = Vec::new();
    if let Some(ga) = GrobArray::unsmob(elt.get_object(symbol)?) {
        for grob in ga.array() {
            match grob.as_spanner() {
                Some(spanner) => result.push(spanner),
                None => grob.programming_error("unexpected grob subtype in grob array"),
            }
        }
    }
    Ok(result)
}

pub(crate) fn init() {
    prim!("ly:pointer-group-interface::add-grob", 3, 0, false, |a| {
        const SUBR: &str = "ly_pointer_group_interface__add_grob";
        let g = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        assert_type(a[1].is_symbol(), SUBR, 2, a[1], "symbol")?;
        let elem = assert_smob::<Grob>(SUBR, 3, a[2], "Grob")?;
        add_grob(g, a[1], elem)?;
        Ok(Value::UNSPECIFIED)
    });
}
