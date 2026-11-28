//! The ties of a chord (lily/tie-column.cc, lily/include/tie-column.hh).

use lilypot_scheme::{R, Value, prim, sym};

use crate::cxx_sort;
use crate::grob::{extract_spanner_set, has_interface};
use crate::layout::directional_element_interface::set_grob_direction;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::null_dereference;
use crate::layout::tie;
use crate::layout::tie_formatting_problem::TieFormattingProblem;

/// The rank of the column of a bound of a tie or a tie column.
fn bound_rank(me: Spanner, d: Direction, function: &str) -> R<usize> {
    match me.get_bound(d)?.and_then(Item::get_column) {
        Some(column) => Ok(column.get_rank()),
        None => null_dereference(function, "a bound that is in a column"),
    }
}

/// `me->set_bound (d, Tie::head (tie, d))`.
fn set_bound_to_head(me: Spanner, tie: Spanner, d: Direction, function: &str) -> R<()> {
    match tie::head(tie, d)? {
        Some(head) => me.set_bound(d, head.grob()),
        None => null_dereference(function, "the note head of a tie"),
    }
}

/// `Tie_column::add_tie`: `static void add_tie (Spanner *me, Spanner *)`
pub fn add_tie(me: Spanner, tie: Spanner) -> R<()> {
    if has_interface(tie.get_y_parent(), sym!("tie-column-interface")) {
        return Ok(());
    }

    if me.get_bound(LEFT)?.is_none() || bound_rank(me, LEFT, "Tie_column::add_tie")? > bound_rank(tie, LEFT, "Tie_column::add_tie")? {
        set_bound_to_head(me, tie, LEFT, "Tie_column::add_tie")?;
        set_bound_to_head(me, tie, RIGHT, "Tie_column::add_tie")?;
    }

    tie.set_y_parent(Some(me.grob()));
    pointer_group_interface::add_grob(me.grob(), sym!("ties"), tie.grob())
}

/// `Tie_column::set_directions`: upstream declares this function in
/// tie-column.hh but defines it nowhere.
pub fn set_directions(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Tie_column::set_directions")
}

/// `Tie_column::new_directions`: upstream declares this function in
/// tie-column.hh but defines it nowhere.
pub fn new_directions(me: &'static Grob) -> R<()> {
    let _ = me;
    unported("Tie_column::new_directions")
}

/// `Tie_column::calc_positioning_done`, the Scheme callback `ly:tie-column::calc-positioning-done`.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;

    let mut ties = extract_spanner_set(me, sym!("ties"))?;
    if ties.is_empty() {
        return Ok(Value::TRUE);
    }

    me.set_property(sym!("positioning-done"), Value::TRUE)?;
    cxx_sort::sort_by(&mut ties, |a, b| tie::less(*a, *b))?;

    let mut problem = TieFormattingProblem::new();
    problem.from_ties(&ties)?;

    let manual_configs = me.get_property(sym!("tie-configuration"))?;
    problem.set_manual_tie_configuration(manual_configs)?;

    let base = problem.generate_optimal_configuration()?;
    for i in 0..base.size() {
        let cp = tie::get_control_points(ties[i].grob(), problem.common_x_refpoint(), &base[i], &problem.details)?;

        ties[i].set_property(sym!("control-points"), cp)?;
        set_grob_direction(ties[i].grob(), base[i].dir)?;

        problem.set_debug_scoring(&base)?;
    }
    Ok(Value::TRUE)
}

/// `Tie_column::before_line_breaking`, the Scheme callback `ly:tie-column::before-line-breaking`.
///
/// Extend the spanner over its Tie constituents.
pub fn before_line_breaking(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else {
        return null_dereference("Tie_column::before_line_breaking", "a tie column that is no spanner");
    };
    // Upstream reads the ties as a property.  They are an object (a grob
    // array), so there is nothing to walk over unless somebody sets a
    // property of this name to a list.
    let mut s = me.get_property(sym!("ties"))?;
    while let Some(cell) = s.as_pair() {
        let Some(tie) = Spanner::unsmob(cell.car()) else {
            return null_dereference("Tie_column::before_line_breaking", "a tie that is no spanner");
        };
        for dir in [LEFT, RIGHT] {
            // The product of a direction and a `vsize` rank is unsigned.
            let directed = |rank: usize| (dir.0 as usize).wrapping_mul(rank);
            if directed(bound_rank(tie, dir, "Tie_column::before_line_breaking")?)
                > directed(bound_rank(me, dir, "Tie_column::before_line_breaking")?)
            {
                set_bound_to_head(me, tie, dir, "Tie_column::before_line_breaking")?;
            }
        }
        s = cell.cdr();
    }

    Ok(Value::UNSPECIFIED)
}

pub(crate) fn init() {
    prim!("ly:tie-column::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
    prim!("ly:tie-column::before-line-breaking", 1, 0, false, |a| before_line_breaking(a[0]));
}
