//! Resolving collisions of accidentals (lily/accidental-placement.cc,
//! lily/include/accidental-placement.hh).

use std::collections::VecDeque;

use lilypot_scheme::{R, Value, prim, sym};

use crate::cxx_sort;
use crate::general::assoc;
use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface, uniquify, vsize_to_scm};
use crate::layout::axis_group_interface::{INT_MAX, null_dereference};
use crate::layout::prelude::*;
use crate::layout::rhythmic_head;

/// `accidental_pitch`: the pitch of the note head the accidental belongs to.
fn accidental_pitch(acc: &'static Grob) -> R<Option<&'static Pitch>> {
    let Some(head) = acc.get_y_parent() else {
        return null_dereference("accidental_pitch", "the Y parent of an accidental");
    };
    let Some(mcause) = head.event_cause()? else {
        warn::programming_error("note head has no event cause", "");
        return Ok(None);
    };

    Ok(mcause.get_property(sym!("pitch")).downcast::<Pitch>())
}

/// `Accidental_placement::add_accidental`: adds the accidental `a` to the
/// column of accidentals of its note name.  With `stagger`, accidentals
/// from different sources (`hash_key`: upstream hashes a pointer that
/// identifies the source, here the caller passes a number that does) get
/// columns of their own.
pub fn add_accidental(me: &'static Grob, a: &'static Grob, stagger: bool, hash_key: usize) -> R<()> {
    let Some(p) = accidental_pitch(a)? else { return Ok(()) };

    a.set_x_parent(Some(me));

    let mut accs = me.get_object(sym!("accidental-grobs"))?;
    let key = Value::cons(Value::int(i64::from(p.notename())), vsize_to_scm(if stagger { hash_key } else { 1 }));
    // assoc, because the keys are pairs.
    let handle = assoc(key, accs).and_then(|h| h.as_pair());
    let entry = Value::cons(a.self_scm(), handle.map_or(Value::NIL, |h| h.cdr()));

    // scm_assoc_set_x
    match handle {
        Some(h) => h.set_cdr(entry),
        None => accs = Value::cons(Value::cons(key, entry), accs),
    }

    me.set_object(sym!("accidental-grobs"), accs);
    Ok(())
}

/// `Accidental_placement::split_accidentals`: adds the accidentals of the
/// placement `accs` that only remind of a tie over a line break to
/// `break_reminder`, and the others to `real_acc`.
pub fn split_accidentals(accs: &'static Grob, break_reminder: &mut Vec<&'static Grob>, real_acc: &mut Vec<&'static Grob>) -> R<()> {
    for entry in accs.get_object(sym!("accidental-grobs"))?.iter() {
        // Upstream dereferences a null pointer for an element that is no grob.
        for a in entry.cdr()?.iter().filter_map(Grob::unsmob) {
            if Grob::unsmob(a.get_object(sym!("tie"))?).is_some() && !a.get_property_bool(sym!("forced"))? {
                break_reminder.push(a);
            } else {
                real_acc.push(a);
            }
        }
    }
    Ok(())
}

/// `Accidental_placement::get_relevant_accidentals`
pub fn get_relevant_accidentals(elts: &[&'static Grob], left: &'static Grob) -> R<Vec<&'static Grob>> {
    let mut br = Vec::new();
    let mut ra = Vec::new();
    let mut ret = Vec::new();
    let Some(left_item) = left.as_item() else {
        return null_dereference("Accidental_placement::get_relevant_accidentals", "a left grob that is no item");
    };
    let right = left_item.break_status_dir() == RIGHT;

    for elt in elts {
        // The two lists are not emptied between placements, so the
        // accidentals of earlier placements are added again, as upstream.
        split_accidentals(elt, &mut br, &mut ra)?;

        ret.extend_from_slice(&ra);

        if right {
            ret.extend_from_slice(&br);
        }
    }
    Ok(ret)
}

/// `Accidental_placement_entry`: the accidentals of one note name.
#[derive(Clone)]
struct AccidentalPlacementEntry {
    horizontal_skylines: SkylinePair,
    grobs: Vec<&'static Grob>,
}

fn ape_priority(a: &AccidentalPlacementEntry) -> f64 {
    // Right is up because we're horizontal.
    a.horizontal_skylines.right()
}

fn ape_less(a: &AccidentalPlacementEntry, b: &AccidentalPlacementEntry) -> bool {
    let size_a = a.grobs.len();
    let size_b = b.grobs.len();
    if size_a != size_b {
        return size_b < size_a;
    }

    ape_priority(a) < ape_priority(b)
}

/// `acc_less`: orders the accidentals of one note name.  The "smallest"
/// ones are placed to the left of the "larger" ones.  Naturals are the
/// largest (so that they are not confused with cancellation naturals);
/// apart from that, the alteration decides (double flats are the smallest).
fn acc_less(a: &'static Grob, b: &'static Grob) -> R<bool> {
    let p = accidental_pitch(a)?;
    let q = accidental_pitch(b)?;

    let (Some(p), Some(q)) = (p, q) else {
        warn::programming_error("these accidentals do not have a pitch", "");
        return Ok(false);
    };

    if p.octave() != q.octave() {
        return Ok(p.octave() < q.octave());
    }

    if p.alteration() == Rational::ZERO {
        return Ok(false);
    }
    if q.alteration() == Rational::ZERO {
        return Ok(true);
    }

    Ok(p.alteration() < q.alteration())
}

/// `stagger_apes`: the biggest columns go closest to the note; among
/// columns of the same size the outer and inner ones alternate.
fn stagger_apes(apes: &mut Vec<AccidentalPlacementEntry>) {
    cxx_sort::sort_by_less(apes, ape_less);
    // The staggering below is based on size: a placement with 4 entries
    // is always closer to the NoteColumn than a placement with 1.  This
    // brings accidentals closer to notes on average while preserving
    // octave alignment.
    let mut ascs: Vec<VecDeque<AccidentalPlacementEntry>> = Vec::new();

    let mut sz = INT_MAX;
    for a in apes.drain(..) {
        let my_sz = a.grobs.len();
        if sz != my_sz {
            ascs.push(VecDeque::new());
        }
        ascs.last_mut().expect("a group of entries").push_back(a);
        sz = my_sz;
    }

    for mut asc in ascs {
        let mut parity = true;
        loop {
            let next = if parity { asc.pop_back() } else { asc.pop_front() };
            let Some(a) = next else { break };
            apes.push(a);
            parity = !parity;
        }
    }

    apes.reverse();
}

/// `build_apes`
fn build_apes(accs: Value) -> R<Vec<AccidentalPlacementEntry>> {
    let mut apes = Vec::new();
    for entry in accs.iter() {
        // Upstream dereferences a null pointer later for an element that is no grob.
        let grobs: Vec<&'static Grob> = entry.cdr()?.iter().filter_map(Grob::unsmob).collect();
        apes.push(AccidentalPlacementEntry { horizontal_skylines: SkylinePair::new(), grobs });
    }

    Ok(apes)
}

/// `set_ape_skylines`: places the accidentals of one note name relative
/// to each other, and collects their skylines.
fn set_ape_skylines(ape: &mut AccidentalPlacementEntry, common: [Option<&'static Grob>; 2], padding: f64) -> R<()> {
    let mut accs = ape.grobs.clone();
    cxx_sort::sort_by(&mut accs, |a, b| acc_less(a, b))?;

    // Each accidental has the same note name, and accidentals in different
    // octaves are assumed not to collide.  Of several accidentals in the
    // same octave, equal ones are printed in overstrike, and different
    // ones shifted to the left so that they do not overlap.
    let mut last_octave = 0;
    let mut offset = 0.0;
    let mut last_offset = 0.0;
    let mut last_alteration = Rational::ZERO;
    for i in (0..accs.len()).rev() {
        let a = accs[i];
        let Some(p) = accidental_pitch(a)? else { continue };

        if i == accs.len() - 1 || p.octave() != last_octave {
            last_offset = 0.0;
            offset = a.extent(Some(a), Axis::X)?.at(LEFT) - padding;
        } else if p.alteration() == last_alteration {
            a.translate_axis(last_offset, Axis::X);
        } else {
            // Our alteration is different from the last one.
            let this_offset = offset - a.extent(Some(a), Axis::X)?.at(RIGHT);
            a.translate_axis(this_offset, Axis::X);

            last_offset = this_offset;
            offset -= a.extent(Some(a), Axis::X)?.length() + padding;
        }

        let mut skyps = SkylinePair::from_value(a.get_property(sym!("horizontal-skylines"))?)?;
        skyps.raise(a.relative_coordinate(common[Axis::X as usize], Axis::X)?);
        skyps.shift(a.relative_coordinate(common[Axis::Y as usize], Axis::Y)?);
        ape.horizontal_skylines.merge(&skyps);

        last_octave = p.octave();
        last_alteration = p.alteration();
    }
    Ok(())
}

/// `extract_heads_and_stems`: the note heads the accidentals may collide
/// with, and their stems.
fn extract_heads_and_stems(apes: &[AccidentalPlacementEntry]) -> R<Vec<&'static Grob>> {
    let mut note_cols: Vec<&'static Grob> = Vec::new();
    let mut ret: Vec<&'static Grob> = Vec::new();

    for ape in apes.iter().rev() {
        for acc in ape.grobs.iter().rev() {
            let Some(head) = acc.get_y_parent() else {
                return null_dereference("extract_heads_and_stems", "the Y parent of an accidental");
            };
            let col = head.get_x_parent();

            match col {
                Some(col) if has_interface(Some(col), sym!("note-column-interface")) => note_cols.push(col),
                _ => ret.push(head),
            }
        }
    }

    // A little kludgy: note columns without accidentals are found through
    // the NoteCollision objects.
    for i in (0..note_cols.len()).rev() {
        let c = note_cols[i].get_x_parent();
        if has_interface(c, sym!("note-collision-interface")) {
            let columns = extract_grob_set(c, sym!("elements"))?;
            note_cols.extend_from_slice(&columns);
        }
    }

    // Now that we have all of the columns, grab all of the note heads.
    for i in (0..note_cols.len()).rev() {
        let note_heads = extract_grob_set(Some(note_cols[i]), sym!("note-heads"))?;
        ret.extend_from_slice(&note_heads);
    }

    // Now that we have all of the heads, grab all of the stems.
    for i in (0..ret.len()).rev() {
        if let Some(s) = rhythmic_head::get_stem(ret[i])? {
            ret.push(s.grob());
        }
    }

    uniquify(&mut ret);
    Ok(ret)
}

/// `common_refpoint_of_accidentals`
fn common_refpoint_of_accidentals(apes: &[AccidentalPlacementEntry], a: Axis) -> Option<&'static Grob> {
    let mut ret: Option<&'static Grob> = None;

    for ape in apes.iter().rev() {
        for g in ape.grobs.iter().rev() {
            ret = match ret {
                None => Some(*g),
                Some(r) => r.common_refpoint(Some(g), a),
            };
        }
    }

    ret
}

/// `build_heads_skyline`
fn build_heads_skyline(heads_and_stems: &[&'static Grob], common: [Option<&'static Grob>; 2]) -> R<Skyline> {
    let mut head_extents = Vec::new();
    for g in heads_and_stems.iter().rev() {
        // C++ leaves the order of the two extents open.
        let x = g.extent(common[Axis::X as usize], Axis::X)?;
        let y = g.pure_y_extent(common[Axis::Y as usize], 0, INT_MAX)?;
        head_extents.push(Box::new(x, y));
    }

    Ok(Skyline::from_boxes(&head_extents, Axis::Y, LEFT))
}

/// `position_apes`: positions the entries, starting from the right, so
/// that they do not collide.  Returns the total width.
fn position_apes(me: &'static Grob, apes: &[AccidentalPlacementEntry], heads_skyline: &Skyline) -> R<Interval> {
    let padding = me.get_property_real(sym!("padding"), 0.2)?;
    let mut left_skyline = heads_skyline.clone();
    left_skyline.raise(-me.get_property_real(sym!("right-padding"), 0.0)?);

    // Add accs entries right-to-left.
    let mut width = Interval::EMPTY;
    let mut last_offset = 0.0;
    for ape in apes.iter().rev() {
        let mut offset = -ape.horizontal_skylines[RIGHT].distance(&left_skyline, 0.1);
        if offset.is_infinite() {
            offset = last_offset;
        } else {
            offset -= padding;
        }

        let mut new_left_skyline = ape.horizontal_skylines[LEFT].clone();
        new_left_skyline.raise(offset);
        new_left_skyline.merge(&left_skyline);
        left_skyline = new_left_skyline;

        // Shift all of the accidentals in this ape.
        for g in ape.grobs.iter().rev() {
            g.translate_axis(offset, Axis::X);
        }

        for d in [LEFT, RIGHT] {
            let mh = ape.horizontal_skylines[d].max_height();
            if !mh.is_infinite() {
                width.add_point(mh + offset);
            }
        }

        last_offset = offset;
    }

    Ok(width)
}

/// `Accidental_placement::calc_positioning_done`, the Scheme callback `ly:accidental-placement::calc-positioning-done`.
///
/// `add_accidental` has grouped the accidentals by note name, so that
/// octaves are placed above each other; they form columns.  The columns
/// are sorted (the biggest ones go closest to the note) and then spaced
/// as closely as possible with skylines.
pub fn calc_positioning_done(smob: Value) -> R {
    let me = assert_smob::<Grob>("calc_positioning_done", 1, smob, "Grob")?;
    if !me.is_live() {
        return Ok(Value::TRUE);
    }

    me.set_property(sym!("positioning-done"), Value::TRUE)?;

    let accs = me.get_object(sym!("accidental-grobs"))?;
    if !accs.is_pair() {
        return Ok(Value::TRUE);
    }

    let mut apes = build_apes(accs)?;

    let mut common: [Option<&'static Grob>; 2] = [Some(me), None];

    let heads_and_stems = extract_heads_and_stems(&apes)?;

    common[Axis::Y as usize] = common_refpoint_of_accidentals(&apes, Axis::Y);
    common[Axis::Y as usize] = common_refpoint_of_array(&heads_and_stems, common[Axis::Y as usize], Axis::Y);
    common[Axis::X as usize] = common_refpoint_of_array(&heads_and_stems, Some(me), Axis::X);
    let padding = me.get_property_real(sym!("padding"), 0.2)?;

    for ape in apes.iter_mut().rev() {
        set_ape_skylines(ape, common, padding)?;
    }
    let heads_skyline = build_heads_skyline(&heads_and_stems, common)?;

    stagger_apes(&mut apes);
    let width = position_apes(me, &apes, &heads_skyline)?;

    me.flush_extent_cache(Axis::X);
    me.set_property(sym!("X-extent"), width.to_value())?;

    Ok(Value::TRUE)
}

pub(crate) fn init() {
    prim!("ly:accidental-placement::calc-positioning-done", 1, 0, false, |a| calc_positioning_done(a[0]));
}
