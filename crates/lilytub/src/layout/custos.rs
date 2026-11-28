//! lily/include/custos.hh.
//!
//! LilyPond 2.26.0 still declares the `Custos` class in this header, but
//! has no C++ code for it any more: there is no custos.cc, and the custos
//! engraver and the custos stencil (`ly:custos::print` is not registered)
//! are written in Scheme (scm/scheme-engravers.scm, scm/output-lib.scm).
//! So there is nothing to port, and the functions below stay what the
//! header makes them: declarations without a definition.

use lilytub_scheme::{R, Value};

use crate::layout::prelude::*;

/// `Custos::create_ledger_line`: `static Stencil create_ledger_line (Interval x_extent, Grob *me)`;
/// declared, but defined nowhere upstream.  The same holds for the private
/// `Custos::add_streepjes`, which has no counterpart here.
pub fn create_ledger_line(x_extent: Interval, me: &'static Grob) -> R<Stencil> {
    let _ = (x_extent, me);
    unported("Custos::create_ledger_line")
}

/// `Custos::print`: declared as a Scheme callback, but defined nowhere upstream.
pub fn print(arg1: Value) -> R {
    let _ = arg1;
    unported("Custos::print")
}

pub(crate) fn init() {}
