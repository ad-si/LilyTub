//! Break substitution (lily/break-substitution.cc).
//!
//! Grobs link to other grobs through their object properties.  Once
//! spanners and breakable items are broken into one piece per system,
//! break substitution makes the systems independent: in every link, a grob
//! is replaced by its piece on the system of the grob holding the link.
//!
//! Breakable items are broken before line breaking already, since their
//! pieces take part in pure calculations.  So there is a first pass over
//! the links held by items, in which the piece to choose is the one with
//! the same break direction rather than the one on the same system.

use lilytub_scheme::value::Vector;
use lilytub_scheme::{R, Value};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::geometry::{Axis, Direction, LEFT, RIGHT};

use super::grob_array::GrobArray;
use super::{Grob, RankInterval, Spanner, System, null_dereference};

/// What the pieces put into a link must have in common with its holder.
#[derive(Clone, Copy)]
enum Criterion {
    Direction(Direction),
    System(System),
}

/// The piece of `sc` that satisfies the criterion, if there is one.
fn substitute_grob(criterion: Criterion, sc: &'static Grob) -> R<Option<&'static Grob>> {
    match criterion {
        Criterion::Direction(d) => {
            if let Some(item) = sc.as_item()
                && item.break_status_dir() != d
            {
                return Ok(item.find_prebroken_piece(d).map(|piece| piece.grob()));
            }
            Ok(Some(sc))
        }
        Criterion::System(line) => {
            let mut sc = sc;
            if sc.get_system()? != Some(line) {
                match sc.find_broken_piece(line)? {
                    Some(piece) => sc = piece,
                    // This grob has no piece on that system.
                    None => return Ok(None),
                }
            }
            if sc.has_in_ancestry(Some(line.grob()), Axis::X) && sc.has_in_ancestry(Some(line.grob()), Axis::Y) {
                return Ok(Some(sc));
            }
            Ok(None)
        }
    }
}

/// The value `src` with all grobs substituted; `src` itself is not
/// changed.  A grob without a piece becomes `*unspecified*`, and is
/// dropped from a grob array.
fn do_break_substitution(criterion: Criterion, src: Value) -> R {
    if let Some(og) = Grob::unsmob(src) {
        return Ok(match substitute_grob(criterion, og)? {
            Some(g) => g.self_scm(),
            None => Value::UNSPECIFIED,
        });
    }
    if let Some(ga) = GrobArray::unsmob(src) {
        let new_arr = GrobArray::new();
        // An array made by the first substitution (by direction) stays
        // unordered if the original is, so that the second one (by system)
        // can take the fast path for unordered arrays as well.
        new_arr.set_ordered(ga.ordered());
        for og in ga.array() {
            if let Some(g) = substitute_grob(criterion, og)? {
                new_arr.add(g);
            }
        }
        return Ok(new_arr.self_scm());
    }
    if let Some(vector) = src.get::<Vector>() {
        let mut items = Vec::with_capacity(vector.len());
        for item in vector.to_vec() {
            items.push(do_break_substitution(criterion, item)?);
        }
        return Ok(Value::vector(items));
    }
    if src.is_pair() {
        // Any nested structure is possible, but large data is typically
        // in the cdr: recurse into the car, loop over the cdr.
        let mut items = Vec::new();
        let mut src = src;
        while let Some(p) = src.as_pair() {
            items.push(do_break_substitution(criterion, p.car())?);
            src = p.cdr();
        }
        let tail = do_break_substitution(criterion, src)?;
        return Ok(Value::list_with_tail(&items, tail));
    }
    Ok(src)
}

/// An item of a grob array, and the systems (counted from the first
/// system of the spanner holding the array) it has pieces on.
struct SubstitutionEntry {
    grob: &'static Grob,
    left: usize,
    right: usize,
}

impl Spanner {
    /// Distributes a long unordered grob array over the pieces of this
    /// spanner in one pass, instead of running through the whole array
    /// once per system: the items are sorted by system first.  Returns
    /// false, having done nothing, if the array does not qualify.
    fn fast_substitute_grob_array(self, sym: Value, grob_array: &GrobArray) -> R<bool> {
        if grob_array.ordered() {
            return Ok(false);
        }

        if grob_array.size() < 15 {
            return Ok(false);
        }

        let system_range = self.spanned_system_rank_interval()?;

        let mut items: Vec<SubstitutionEntry> = Vec::new();
        let mut spanners: Vec<&'static Grob> = Vec::new();
        for g in grob_array.array() {
            if let Some(it) = g.as_item() {
                let mut sr = it.spanned_system_rank_interval()?;
                sr.intersect(system_range);
                sr.translate_back(system_range.at(LEFT));
                items.push(SubstitutionEntry { grob: g, left: sr.left, right: sr.right });
            } else {
                spanners.push(g);
            }
        }

        items.sort_by_key(|entry| entry.left);

        let mut item_indices = vec![RankInterval::empty(); system_range.length() + 1];
        for (i, entry) in items.iter().enumerate() {
            // An item with no piece in the range has wrapped-around ends,
            // for which upstream reads and writes out of bounds; here the
            // systems that do not exist are left out.
            let last = entry.right.min(item_indices.len() - 1);
            for j in entry.left..=last {
                if let Some(indices) = item_indices.get_mut(j) {
                    indices.add_point(i);
                }
            }
        }

        // Sorting the spanners would be a waste of time: the staff
        // spanners span the entire score.

        let broken_intos = self.broken_intos();
        assert!(broken_intos.len() == system_range.length() + 1 || (broken_intos.is_empty() && system_range.length() == 0));

        for (i, sc) in broken_intos.iter().enumerate() {
            let new_array = match GrobArray::unsmob(sc.get_object(sym)?) {
                Some(array) => array,
                None => {
                    let array = GrobArray::new();
                    sc.set_object(sym, array.self_scm());
                    array
                }
            };

            let Some(system) = sc.get_system()? else {
                return null_dereference("substitute_grob", "a broken piece of a spanner that is on no system");
            };

            let range = item_indices[i];
            if !range.is_empty() {
                for entry in &items[range.at(LEFT)..=range.at(RIGHT)] {
                    if let Some(g) = substitute_grob(Criterion::System(system), entry.grob)? {
                        new_array.add(g);
                    }
                }
            }

            for og in &spanners {
                if let Some(g) = substitute_grob(Criterion::System(system), og)? {
                    new_array.add(g);
                }
            }
        }

        Ok(true)
    }

    /// Not in upstream: gives each piece of this spanner its version of the
    /// grob array, as `do_break_substitution` would, without running
    /// through the whole array once per piece.  A grob can only be
    /// substituted on its own system or on that of one of its pieces, so
    /// each piece visits just the grobs that may have a substitute on its
    /// system, in the order of the array.  For ordered arrays, which
    /// `fast_substitute_grob_array` leaves alone; on a long score,
    /// `pure-relevant-grobs` of each staff and the `elements` and `columns`
    /// of the system otherwise take time quadratic in its length.  Returns
    /// false, having done nothing, if the array does not qualify.
    fn indexed_substitute_grob_array(self, sym: Value, grob_array: &GrobArray) -> R<bool> {
        let pieces = self.broken_intos();
        if pieces.len() < 2 || grob_array.size() < 15 {
            return Ok(false);
        }
        let mut systems = Vec::with_capacity(pieces.len());
        for sc in &pieces {
            match sc.get_system()? {
                Some(system) => systems.push(system),
                // Left to the general case, which reports it.
                None => return Ok(false),
            }
        }
        let mut pieces_by_rank: FxHashMap<usize, SmallVec<[usize; 1]>> = FxHashMap::default();
        for (i, system) in systems.iter().enumerate() {
            pieces_by_rank.entry(system.get_rank()).or_default().push(i);
        }

        // The grobs, by index in the array, that each piece is to visit.
        let grobs = grob_array.array();
        let mut visits: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
        let mut ranks: SmallVec<[usize; 4]> = SmallVec::new();
        for (j, og) in grobs.iter().enumerate() {
            // The systems of `og` and of the pieces that `find_broken_piece`
            // may return.
            ranks.clear();
            if let Some(system) = og.get_system()? {
                ranks.push(system.get_rank());
            }
            if let Some(item) = og.as_item() {
                for d in [LEFT, RIGHT] {
                    if let Some(piece) = item.find_prebroken_piece(d)
                        && let Some(system) = piece.grob().get_system()?
                    {
                        ranks.push(system.get_rank());
                    }
                }
            } else if let Some(spanner) = og.as_spanner() {
                // Pieces are found by their rank relative to the first.
                let broken = spanner.broken_intos();
                if let Some(first) = broken.first() {
                    let Some(system) = first.get_system()? else { return Ok(false) };
                    ranks.extend(system.get_rank()..system.get_rank() + broken.len());
                }
            }
            ranks.sort_unstable();
            ranks.dedup();
            for rank in &ranks {
                for &i in pieces_by_rank.get(rank).into_iter().flatten() {
                    visits[i].push(j);
                }
            }
        }

        for ((sc, system), visit) in pieces.iter().zip(systems).zip(visits) {
            let new_arr = GrobArray::new();
            new_arr.set_ordered(grob_array.ordered());
            for j in visit {
                if let Some(g) = substitute_grob(Criterion::System(system), grobs[j])? {
                    new_arr.add(g);
                }
            }
            sc.set_object(sym, new_arr.self_scm());
        }
        Ok(true)
    }

    /// Gives each piece of this spanner its version of the object
    /// property `sym`, whose value in the original is `val`.
    pub fn substitute_one_mutable_property(self, sym: Value, val: Value) -> R<()> {
        if let Some(grob_array) = GrobArray::unsmob(val)
            && (self.fast_substitute_grob_array(sym, grob_array)? || self.indexed_substitute_grob_array(sym, grob_array)?)
        {
            return Ok(());
        }

        for sc in self.broken_intos() {
            let Some(system) = sc.get_system()? else {
                return null_dereference("substitute_grob", "a broken piece of a spanner that is on no system");
            };

            let newval = do_break_substitution(Criterion::System(system), val)?;
            sc.set_object(sym, newval);
        }
        Ok(())
    }
}

impl Grob {
    /// Replaces the object alist by the substituted entries of `alist`.
    /// A property whose value is a grob without a suitable piece is left
    /// out altogether.
    fn substitute_object_alist(&self, criterion: Criterion, alist: Value) -> R<()> {
        // `alist` may be the object alist itself; the new one is built in
        // place, entry by entry, as upstream does.
        self.object_alist.set(Value::NIL);
        self.object_keys.set(0);
        let mut tail: Option<&'static lilytub_scheme::value::Pair> = None;
        let mut s = alist;
        while let Some(p) = s.as_pair() {
            let sym = p.car().car()?;
            let val = p.car().cdr()?;

            let val = do_break_substitution(criterion, val)?;

            if !val.is_unspecified() {
                let cell = Value::cons(Value::cons(sym, val), Value::NIL);
                match tail {
                    Some(last) => last.set_cdr(cell),
                    None => self.object_alist.set(cell),
                }
                self.object_keys.set(self.object_keys.get() | super::property::key_bit(sym));
                tail = cell.as_pair();
            }
            s = p.cdr();
        }
        Ok(())
    }

    /// `substitute_object_links (Direction, SCM)`.
    pub(super) fn substitute_object_links_direction(&self, crit: Direction, orig: Value) -> R<()> {
        self.substitute_object_alist(Criterion::Direction(crit), orig)
    }

    /// `substitute_object_links (System *, SCM)`.
    pub(super) fn substitute_object_links_system(&self, crit: System, orig: Value) -> R<()> {
        self.substitute_object_alist(Criterion::System(crit), orig)
    }
}
