//! Arrows between the vowels of lyrics (lily/vowel-transition.cc,
//! lily/include/vowel-transition.hh).

use lilytub_scheme::{R, Value, error, prim, sym};

use crate::general::assoc;
use crate::grob::{get_root_system, missing, spanned_time_interval};
use crate::layout::lyric_hyphen::bounds_protrusion;
use crate::layout::prelude::*;

fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "GNU LilyPond dereferences a null pointer for ~a", &[Value::str(what)])
}

/// `ly_assoc_get (key, alist, SCM_BOOL_F)`.
fn assoc_get(key: Value, alist: Value) -> R {
    assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
    Ok(match assoc(key, alist).and_then(Value::as_pair) {
        Some(handle) => handle.cdr(),
        None => Value::FALSE,
    })
}

/// `Vowel_transition::set_spacing_rods`, the Scheme callback `ly:vowel-transition::set-spacing-rods`.
pub fn set_spacing_rods(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else {
        return type_error("set_spacing_rods", 1, smob, "Spanner");
    };

    let minimum_length = me.get_property(sym!("minimum-length"))?;
    let broken_length = me.get_property(sym!("minimum-length-after-break"))?;
    if number::is_number(minimum_length) || number::is_number(broken_length) {
        let root = get_root_system(me.grob());
        let [Some(left), Some(right)] = me.get_bounds()? else {
            return Ok(Value::UNSPECIFIED);
        };

        let Some(root) = root else {
            return null_dereference("Vowel_transition::set_spacing_rods", "a spanner whose Y ancestors do not end in a system");
        };
        let (Some(left_col), Some(right_col)) = (left.get_column(), right.get_column()) else {
            return null_dereference("System::broken_col_range", "a bound of a spanner that is in no column");
        };
        let cols = root.broken_col_range(left_col.item(), right_col.item())?;

        let mut padding = Drul::new(0.0, 0.0);
        let mut padding_broken = Drul::new(0.0, 0.0);
        for d in [LEFT, RIGHT] {
            let bound_details = me.get_property(sym!("bound-details"))?;
            let details = assoc_get(if d == LEFT { sym!("left") } else { sym!("right") }, bound_details)?;
            let details_broken = assoc_get(if d == LEFT { sym!("left-broken") } else { sym!("right-broken") }, bound_details)?;
            if !details.is_false() {
                padding[d] = to_real(assoc_get(sym!("padding"), details)?, 0.0);
            }
            if !details_broken.is_false() {
                padding_broken[d] = to_real(assoc_get(sym!("padding"), details_broken)?, 0.0);
            }
        }

        if let (Some(first), Some(last)) = (cols.first(), cols.last()) {
            // Before the line break.
            let before_break_right = first.find_prebroken_piece(LEFT);
            let mut distance = to_real(minimum_length, 0.0);
            distance += padding[LEFT];
            distance += padding_broken[RIGHT];
            distance += bounds_protrusion(Some(left), before_break_right)?;
            missing::rod_add_to_cols(Some(left), before_break_right, &mut distance)?;

            // After the line break.
            let after_break_left = last.find_prebroken_piece(RIGHT);

            let mut segment_time = spanned_time_interval(after_break_left, Some(right))?;
            segment_time.at_mut(LEFT).grace_part = Rational::ZERO;

            // Space is added only if the vowel transition is drawn, i.e.
            // if it does not end on the first note after the break, or if
            // after-line-breaking is set.
            if segment_time.length() != Moment::ZERO || me.get_property_data(sym!("after-line-breaking")) == Value::TRUE {
                let mut distance =
                    if number::is_number(broken_length) { to_real(broken_length, 0.0) } else { to_real(minimum_length, 0.0) };
                distance += padding_broken[LEFT];
                distance += padding[RIGHT];
                distance += bounds_protrusion(after_break_left, Some(right))?;
                missing::rod_add_to_cols(after_break_left, Some(right), &mut distance)?;
            }
        }

        let mut distance = to_real(minimum_length, 0.0);
        for d in [LEFT, RIGHT] {
            distance += padding[d];
        }
        distance += bounds_protrusion(Some(left), Some(right))?;
        missing::rod_add_to_cols(Some(left), Some(right), &mut distance)?;

        if let Some(left_pbp) = right.find_prebroken_piece(LEFT) {
            // Quirk: the rod is reused.  Its left end is the column of the
            // left bound by now, and its distance includes the offsets of
            // the previous bounds in their columns.
            missing::rod_add_to_cols(left.get_column().map(PaperColumn::item), Some(left_pbp), &mut distance)?;
        }
    }

    Ok(Value::UNSPECIFIED)
}

pub(crate) fn init() {
    prim!("ly:vowel-transition::set-spacing-rods", 1, 0, false, |a| set_spacing_rods(a[0]));
}
