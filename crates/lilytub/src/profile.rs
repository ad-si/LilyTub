//! Statistics of property accesses, for `-dprofile-property-accesses`
//! (lily/profile.cc).
//!
//! Upstream counts context and prob property accesses only in builds
//! with `CHECKING`, which the reference build is not; grob object
//! accesses (`Grob::internal_get_object`) are counted in every build.

use std::cell::Cell;

use lilytub_scheme::hashtable::{Mode, make_table, table_ref, table_set};
use lilytub_scheme::{R, Value, prim, sym};

use crate::scm::scm_to_int;

/// The tables of property accesses.
#[derive(Clone, Copy)]
pub enum LookupTable {
    Context,
    Grob,
    Prob,
}

thread_local! {
    static TABLES: [Cell<Option<Value>>; 3] = const { [Cell::new(None), Cell::new(None), Cell::new(None)] };
}

fn table(which: LookupTable) -> Option<Value> {
    TABLES.with(|t| t[which as usize].get())
}

/// `note_property_access`: counts one access to property `sym`.
pub fn note_property_access(which: LookupTable, sym: Value) -> R<()> {
    let table = match table(which) {
        Some(t) => t,
        None => {
            // `scm_c_make_hash_table (259)`: the size is only a hint.
            let t = make_table();
            TABLES.with(|tables| tables[which as usize].set(Some(t)));
            t
        }
    };
    let count = match table_ref(table, sym, Mode::Eq) {
        Some(count) => scm_to_int(count)? + 1,
        None => 1,
    };
    table_set(table, sym, Value::int(i64::from(count)), Mode::Eq);
    Ok(())
}

pub(crate) fn init() {
    prim!("ly:property-lookup-stats", 1, 0, false, |a| {
        let which = if a[0] == sym!("context") {
            Some(LookupTable::Context)
        } else if a[0] == sym!("prob") {
            Some(LookupTable::Prob)
        } else if a[0] == sym!("grob") {
            Some(LookupTable::Grob)
        } else {
            None
        };
        Ok(which.and_then(table).unwrap_or_else(make_table))
    });
}
