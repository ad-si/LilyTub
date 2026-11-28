//! Port of lily/ledger-line-spanner.cc: the `Ledger_line_spanner` class,
//! which upstream defines inside the `.cc` file.  The spanner draws the
//! ledger lines of a staff; it is a separate grob because it has to process
//! all potential collisions between all note heads.

use std::collections::BTreeMap;

use lilypot_scheme::{R, Value, prim, sym};

use crate::cxx_sort;
use crate::grob::{common_refpoint_of_array, extract_grob_set, extract_item_set, missing};
use crate::layout::note_head::default_font;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer::{cxx_max, null_dereference, spanner_arg};
use crate::layout::{staff_symbol, staff_symbol_referencer};
use crate::misc::contract_mul_sub;
use crate::stencil;

/// `Interval_set::interval_union` (flower/interval-set.cc): the union of
/// the intervals as disjoint intervals, from left to right.
fn interval_union(mut ivs: Vec<Interval>) -> Vec<Interval> {
    // `Interval::left_less`
    cxx_sort::sort_by_less(&mut ivs, |a, b| a.left < b.left);

    let mut ret: Vec<Interval> = Vec::new();
    let Some(&front) = ivs.first() else { return ret };
    ret.push(front);

    // Go over the intervals from left to right.  If the current interval
    // overlaps with the last one, they are merged.  Otherwise, the
    // current interval is appended.
    for &iv in &ivs[1..] {
        let last = ret.last_mut().expect("a non-empty union");
        if last.right >= iv.left {
            last.right = cxx_max(last.right, iv.right);
        } else if !iv.is_empty() {
            ret.push(iv);
        }
    }

    ret
}

/// `set_rods`: keeps two columns with ledgered heads on the same side of
/// the staff apart.
fn set_rods(
    current_extents: &Drul<Interval>,
    previous_extents: &Drul<Interval>,
    current_column: Option<Item>,
    previous_column: Option<Item>,
    min_length: f64,
) -> R<()> {
    for d in [UP, DOWN] {
        if !current_extents[d].is_empty() && !previous_extents[d].is_empty() {
            // The heads are visited from right to left.
            let mut distance = contract_mul_sub(2.0, min_length, previous_extents[d].at(LEFT)) + current_extents[d].at(RIGHT);
            missing::rod_add_to_cols(current_column, previous_column, &mut distance)?;
        }
    }
    Ok(())
}

/// `Ledger_line_spanner::set_spacing_rods`, the Scheme callback `ly:ledger-line-spanner::set-spacing-rods`.
pub fn set_spacing_rods(smob: Value) -> R {
    // Upstream does not check the argument.
    let me = spanner_arg("set_spacing_rods", 1, smob)?;
    let me = me.grob();

    // Find the size of the note heads.
    let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? else {
        me.suicide();
        return Ok(Value::NIL);
    };

    let min_length_fraction = me.get_property_real(sym!("minimum-length-fraction"), 0.15)?;

    let mut current_extents = Drul::new(Interval::EMPTY, Interval::EMPTY);
    let mut previous_extents = Drul::new(Interval::EMPTY, Interval::EMPTY);
    let mut current_head_width = 0.0;
    let mut previous_column: Option<Item> = None;
    let mut current_column: Option<Item> = None;
    let halfspace = staff_symbol::staff_space(staff)? / 2.0;

    // Unused, as upstream; the extent is still computed there.
    let mut staff_extent = staff.extent(Some(staff), Axis::Y)?;
    staff_extent *= 1.0 / halfspace;

    // The heads are run through in one loop: since the spanner can contain
    // a lot of note heads, superlinear performance is too slow.
    let heads = extract_item_set(me, sym!("note-heads"))?;
    for &h in heads.iter().rev() {
        let pos = staff_symbol_referencer::get_rounded_position(h.grob())?;
        if staff_symbol::ledger_positions(staff, pos, None)?.is_empty() {
            continue;
        }

        // Ambitus heads can appear out of order in the array, but as part
        // of prefatory matter, they need no rods.
        if h.internal_has_interface(sym!("ambitus-interface")) {
            continue;
        }

        let column = h.get_column().map(|c| c.item());
        if current_column != column {
            set_rods(&current_extents, &previous_extents, current_column, previous_column, current_head_width * min_length_fraction)?;

            previous_column = current_column;
            current_column = column;
            previous_extents = current_extents;

            current_extents[DOWN].set_empty();
            current_extents[UP].set_empty();
            current_head_width = 0.0;
        }

        let head_extent = h.extent(column.map(|c| c.grob()), Axis::X)?;
        let vdir = Direction(pos.signum());
        if vdir == CENTER {
            continue;
        }

        current_extents[vdir].unite(head_extent);
        current_head_width = cxx_max(current_head_width, head_extent.length());
    }

    if previous_column.is_some() && current_column.is_some() {
        set_rods(&current_extents, &previous_extents, current_column, previous_column, current_head_width * min_length_fraction)?;
    }

    Ok(Value::UNSPECIFIED)
}

/// `Head_data`.
struct HeadData {
    position: i32,
    ledger_positions: Vec<f64>,
    head_extent: Interval,
    ledger_extent: Interval,
    accidental_extent: Interval,
    ledger_shortening_range: Interval,
}

/// `Ledger_request`.
struct LedgerRequest {
    max_ledger_extent: Interval,
    max_head_extent: Interval,
    max_position: i32,
    heads: Vec<HeadData>,
    /// The x-extents of the ledger lines by vertical ledger line position,
    /// in ascending order of the positions (`std::map<Real, …>`).
    ledger_extents: Vec<(f64, Vec<Interval>)>,
}

impl LedgerRequest {
    fn new() -> LedgerRequest {
        LedgerRequest {
            max_ledger_extent: Interval::EMPTY,
            max_head_extent: Interval::EMPTY,
            max_position: 0,
            heads: Vec::new(),
            ledger_extents: Vec::new(),
        }
    }

    /// `ledger_extents_[lpos].push_back (x_extent)`.
    fn add_ledger_extent(&mut self, lpos: f64, x_extent: Interval) {
        let index = self.ledger_extents.partition_point(|(key, _)| *key < lpos);
        if index == self.ledger_extents.len() || lpos < self.ledger_extents[index].0 {
            self.ledger_extents.insert(index, (lpos, Vec::new()));
        }
        self.ledger_extents[index].1.push(x_extent);
    }
}

/// `Ledger_line_spanner::print`, the Scheme callback `ly:ledger-line-spanner::print`.
pub fn print(smob: Value) -> R {
    // Upstream does not check the argument.
    let me = spanner_arg("print", 1, smob)?;
    let me = me.grob();

    // Generate ledger requests from note head properties, etc.
    let heads = extract_grob_set(Some(me), sym!("note-heads"))?;

    if heads.is_empty() {
        return Ok(Value::NIL);
    }

    let Some(staff) = staff_symbol_referencer::get_staff_symbol(me)? else {
        return Ok(Value::NIL);
    };

    let halfspace = staff_symbol::staff_space(staff)? / 2.0;

    let mut staff_extent = staff.extent(Some(staff), Axis::Y)?;
    staff_extent *= 1.0 / halfspace;

    let length_fraction = me.get_property_real(sym!("length-fraction"), 0.25)?;

    let mut common_x = common_refpoint_of_array(&heads, Some(me), Axis::X);
    for head in heads.iter().rev() {
        if let Some(g) = Grob::unsmob(head.get_object(sym!("accidental-grob"))?) {
            let Some(common) = common_x else {
                return null_dereference("Ledger_line_spanner::print", "note heads without a common X reference point");
            };
            common_x = common.common_refpoint(Some(g), Axis::X);
        }
    }

    // `std::map<vsize, Drul_array<Ledger_request>>`.
    let mut reqs: BTreeMap<usize, Drul<LedgerRequest>> = BTreeMap::new();
    for head in heads.iter().rev() {
        let Some(h) = head.as_item() else {
            return null_dereference("Ledger_line_spanner::print", "a note head that is not an item");
        };

        let pos = staff_symbol_referencer::get_rounded_position(h.grob())?;
        let ledger_positions = staff_symbol::ledger_positions(staff, pos, Some(h))?;

        // All notes that produce ledgers are dealt with, and any notes
        // that fall outside the staff without producing ledgers, such as
        // notes in the first space just beyond the staff.
        if !ledger_positions.is_empty() || !staff_extent.contains(f64::from(pos)) {
            let head_extent = h.extent(common_x, Axis::X)?;
            let mut ledger_extent = head_extent;
            ledger_extent.widen(length_fraction * head_extent.length());

            let vdir = Direction((if pos != 0 { pos } else { 1 }).signum());
            let Some(column) = h.get_column() else {
                return null_dereference("Ledger_line_spanner::print", "a note head that is in no column");
            };
            let rank = column.get_rank();

            let req = &mut reqs.entry(rank).or_insert_with(|| Drul::new(LedgerRequest::new(), LedgerRequest::new()))[vdir];
            req.max_ledger_extent.unite(ledger_extent);
            req.max_head_extent.unite(head_extent);
            req.max_position = vdir.0 * (vdir.0 * req.max_position).max(vdir.0 * pos);
            let mut hd = HeadData {
                position: pos,
                ledger_positions,
                head_extent,
                ledger_extent,
                accidental_extent: Interval::EMPTY,
                ledger_shortening_range: Interval::EMPTY,
            };
            if let Some(g) = Grob::unsmob(h.get_object(sym!("accidental-grob"))?) {
                hd.accidental_extent = g.extent(common_x, Axis::X)?;
                let mut glyph = String::new();
                if g.get_property_bool(sym!("parenthesized"))? {
                    glyph = "accidentals.rightparen".to_owned();
                } else {
                    let glyph_scm = g.get_property(sym!("glyph-name"))?;
                    if let Some(name) = glyph_scm.as_string() {
                        glyph = name;
                    }
                }
                if !glyph.is_empty() {
                    let fm = default_font(g)?;
                    hd.ledger_shortening_range = fm.ledger_shortening_range(&glyph) * (1.0 / halfspace);
                    // Compensate for rounding errors.
                    hd.ledger_shortening_range.widen(1e-3);
                }
            }
            reqs.get_mut(&rank).expect("the request just made")[vdir].heads.push(hd);
        }
    }

    if reqs.is_empty() {
        return Ok(Value::NIL);
    }

    // Iterate through the ledger requests and, when ledger lines will be
    // too close together horizontally, shorten the maximal ledger extent
    // to produce more space between them.
    let gap = me.get_property_real(sym!("gap"), 0.1)?;
    let ranks: Vec<usize> = reqs.keys().copied().collect();
    for pair in ranks.windows(2) {
        let (last_rank, i_rank) = (pair[0], pair[1]);
        for d in [DOWN, UP] {
            // Some requests are 'empty', because notes are not above AND
            // below the staff for a given rank.
            let last_max_position = reqs[&last_rank][d].max_position;
            let i_max_position = reqs[&i_rank][d].max_position;
            if !staff_extent.contains(f64::from(last_max_position)) && !staff_extent.contains(f64::from(i_max_position)) {
                // The midpoint between the furthest bounds of the two heads.
                let center = (reqs[&last_rank][d].max_head_extent.at(RIGHT) + reqs[&i_rank][d].max_head_extent.at(LEFT)) / 2.0;

                // Do both requests have notes further than the first
                // space beyond the staff?  (Due to the tilt of quarter
                // note heads.)
                let both = !staff_extent.contains(f64::from(last_max_position - last_max_position.signum()))
                    && !staff_extent.contains(f64::from(i_max_position - i_max_position.signum()));

                for which in [LEFT, RIGHT] {
                    let rank = if which == LEFT { last_rank } else { i_rank };
                    let lr = &mut reqs.get_mut(&rank).expect("a ledger request")[d];

                    let limit = center + if both { which.sign() * gap / 2.0 } else { 0.0 };

                    *lr.max_ledger_extent.at_mut(-which) =
                        which.sign() * cxx_max(which.sign() * lr.max_ledger_extent.at(-which), which.sign() * limit);
                }
            }
        }
    }

    // Iterate through the ledger requests and the data they have about
    // each note head to generate the final extents for all ledger lines.
    // Note heads of different widths produce different ledger extents.
    for dir_reqs in reqs.values_mut() {
        for d in [DOWN, UP] {
            let lr = &mut dir_reqs[d];
            for h in 0..lr.heads.len() {
                let pos = lr.heads[h].position;

                // TODO upstream: shall this be made user-configurable?
                let ledger_shortening_range = lr.heads[h].ledger_shortening_range;

                // The ledger extents are limited to a maximum, to preserve
                // space between ledgers when note heads get close.
                if !lr.max_ledger_extent.is_empty() {
                    let max_ledger_extent = lr.max_ledger_extent;
                    lr.heads[h].ledger_extent.intersect(max_ledger_extent);
                }
                let ledger_size = lr.heads[h].ledger_extent;
                let head_size = lr.heads[h].head_extent;
                let acc_extent = lr.heads[h].accidental_extent;

                // Iterate through the ledgers for a given note head.
                for l in 0..lr.heads[h].ledger_positions.len() {
                    let lpos = lr.heads[h].ledger_positions[l];
                    let mut x_extent = ledger_size;

                    // Notes with accidental signs get shorter ledgers.
                    if ledger_shortening_range.contains(lpos - f64::from(pos)) && !acc_extent.is_empty() {
                        let dist = (acc_extent.right + head_size.left) / 2.0;
                        let left_shorten = cxx_max(-ledger_size.at(LEFT) + dist, 0.0);
                        *x_extent.at_mut(LEFT) += left_shorten;
                    }
                    if x_extent.is_empty() {
                        continue;
                    }

                    lr.add_ledger_extent(lpos, x_extent);
                }
            }
        }
    }

    // Create the stencil for the ledger line spanner by iterating through
    // the ledger requests and their data on ledger extents.
    let mut ledgers = Stencil::default();
    let thickness = staff_symbol::get_ledger_line_thickness(staff)?;
    let half_thickness = thickness * 0.5;
    let y_extent = Interval::new(-half_thickness, half_thickness);

    for dir_reqs in reqs.values() {
        for d in [DOWN, UP] {
            for (lpos, extents) in &dir_reqs[d].ledger_extents {
                // When the extents of two ledgers at the same vertical
                // position overlap horizontally, they are merged into a
                // single stencil.  In rare cases they do not overlap and
                // are not merged.
                let merged = interval_union(extents.clone());
                for x_extent in merged {
                    // The ledger line thickness is the blot diameter.
                    let mut line = stencil::round_filled_box(Box::new(x_extent, y_extent), thickness);

                    line.translate_axis(lpos * halfspace, Axis::Y)?;
                    ledgers.add_stencil(&line);
                }
            }
        }
    }

    ledgers.translate_axis(-me.relative_coordinate(common_x, Axis::X)?, Axis::X)?;

    Ok(ledgers.to_value())
}

pub(crate) fn init() {
    prim!("ly:ledger-line-spanner::print", 1, 0, false, |a| print(a[0]));
    prim!("ly:ledger-line-spanner::set-spacing-rods", 1, 0, false, |a| set_spacing_rods(a[0]));
}

#[cfg(test)]
mod tests {
    use lilypot_scheme::{R, Value, apply, eval, intern, module};

    use crate::layout::prelude::*;

    /// The ledger lines of heads in two columns with consecutive ranks,
    /// which the differential Scheme tests cannot make: the scenarios of
    /// tests/grob-oracle/ledger-lines-common.scm against what LilyPond
    /// prints for them in a real score (tests/grob-oracle/ledger-lines.ly).
    #[test]
    fn neighbouring_columns_match_lilypond() {
        lilypot_scheme::run(|| {
            let data_dir = crate::boot::data_dir().expect("data directory");
            let result: R<()> = crate::boot::init(&data_dir).and_then(|()| {
                module::set_current_module(crate::scm::lily_module());
                let dir = format!("{}/tests/grob-oracle", env!("CARGO_MANIFEST_DIR"));
                eval::load_file(&format!("{dir}/ledger-lines-common.scm"))?;

                let layout = OutputDef::new();
                layout.set_variable(intern("line-thickness"), Value::real(0.1));
                layout.set_variable(intern("staff-space"), Value::real(1.0));
                layout.set_variable(intern("blot-diameter"), Value::real(0.04));
                let make_grob =
                    apply(eval::eval_str("(lambda (layout) (lambda (name) (lilypot:make-grob name layout)))")?, &[layout.value()])?;
                let make = |name: &str| -> R<&'static Grob> { Ok(Grob::unsmob(apply(make_grob, &[intern(name)])?).expect("a grob")) };

                // The columns of the first time step of a score.
                let system = make("System")?;
                let left = make("NonMusicalPaperColumn")?;
                let right = make("PaperColumn")?;
                for (rank, column) in [left, right].into_iter().enumerate() {
                    column.as_paper_column().expect("a paper column").set_rank(rank);
                    column.set_x_parent(Some(system));
                }

                let report = eval::eval_str(
                    "(lambda (make-grob left right) (with-output-to-string (lambda () (ledger-lines-report make-grob left right))))",
                )?;
                let text = apply(report, &[make_grob, left.self_scm(), right.self_scm()])?.as_string().expect("a string");
                let expected = std::fs::read_to_string(format!("{dir}/ledger-lines.expected")).expect("recorded output");
                assert_eq!(text, expected);
                Ok(())
            });
            if result.is_err() {
                panic!("{}", lilypot_scheme::report_error());
            }
        });
    }
}
