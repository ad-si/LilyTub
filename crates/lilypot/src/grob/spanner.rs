//! Spanners: grobs attached between two columns, such as slurs and beams
//! (lily/spanner.cc, lily/spanner-scheme.cc).

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::ops::Deref;

use lilypot_scheme::hashtable::{self, Mode};
use lilypot_scheme::{R, Value, number, prim, sym};

use crate::cxx_sort;
use crate::general::assoc;
use crate::geometry::{Axis, CENTER, Direction, Interval, LEFT, RIGHT};
use crate::moment::Moment;
use crate::rational::Rational;
use crate::scm::{assert_type, to_real, type_error};

use super::interval_t::vsize_to_scm;
use super::item::item_arg;
use super::{
    ClassData, Grob, IntervalT, Item, PaperColumn, RankInterval, System, get_root_system, is_real_pair, missing, null_dereference,
    spanned_time_interval,
};

/// The members `Spanner` adds to `Grob`.
pub(super) struct SpannerData {
    spanned_drul: [Cell<Option<Item>>; 2],
    /// Hash table from `(name start . end)` to the cached value; made on
    /// first use.
    pure_property_cache: Cell<Option<Value>>,
    /// The pieces this spanner was broken into, one per system, in order.
    broken_intos: RefCell<Vec<Spanner>>,
    break_index: Cell<usize>,
}

impl SpannerData {
    pub(super) fn new() -> SpannerData {
        SpannerData {
            spanned_drul: [Cell::new(None), Cell::new(None)],
            pure_property_cache: Cell::new(None),
            broken_intos: RefCell::new(Vec::new()),
            break_index: Cell::new(0),
        }
    }
}

fn drul_index(d: Direction) -> usize {
    if d.0 < 0 { 0 } else { 1 }
}

/// A grob of class `Spanner` or `System` (upstream's `Spanner *`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Spanner(pub(super) &'static Grob);

impl Deref for Spanner {
    type Target = Grob;
    fn deref(&self) -> &Grob {
        self.0
    }
}

/// `Spanner::get_system`: the system both bounds are on.
pub(super) fn get_system(me: Spanner) -> R<Option<System>> {
    if let Some(left) = me.get_bound(LEFT)?
        && let Some(right) = me.get_bound(RIGHT)?
        && let Some(system) = left.get_system()?
        && Some(system) == right.get_system()?
    {
        return Ok(Some(system));
    }
    Ok(None)
}

/// `Spanner::spanned_column_rank_interval`.
pub(super) fn spanned_column_rank_interval(me: Spanner) -> R<RankInterval> {
    let mut iv = RankInterval::new(0, 0);
    for d in [LEFT, RIGHT] {
        if let Some(b) = me.get_bound(d)?
            && let Some(col) = b.get_column()
        {
            *iv.at_mut(d) = col.get_rank();
        }
    }
    Ok(iv)
}

/// `Spanner::spanned_system_rank_interval`.
pub(super) fn spanned_system_rank_interval(me: Spanner) -> R<RankInterval> {
    let mut rv = RankInterval::empty();

    if let Some(st) = get_system(me)? {
        rv = RankInterval::new(st.get_rank(), st.get_rank());
    } else {
        let broken_intos = me.broken_intos();
        if let (Some(front), Some(back)) = (broken_intos.first(), broken_intos.last()) {
            rv = RankInterval::new(system_of_piece(*front)?.get_rank(), system_of_piece(*back)?.get_rank());
        }
    }
    Ok(rv)
}

/// The system of a broken piece, which upstream takes for granted.
fn system_of_piece(piece: Spanner) -> R<System> {
    match get_system(piece)? {
        Some(system) => Ok(system),
        None => null_dereference("Spanner::get_system", "a broken piece of a spanner that is on no system"),
    }
}

impl Spanner {
    /// `Spanner::Spanner (SCM)`: a new spanner with the given immutable properties.
    pub fn new(props: Value) -> R<Spanner> {
        let grob = Grob::construct(props, ClassData::Spanner(SpannerData::new()))?;
        grob.add_interface(sym!("spanner-interface"));
        Ok(Spanner(grob))
    }

    /// `Spanner::Spanner (Spanner const &)`: the copy has no bounds and is
    /// not broken.
    pub(super) fn new_copy(src: &Grob) -> Spanner {
        Spanner(Grob::construct_copy(src, ClassData::Spanner(SpannerData::new())))
    }

    /// `unsmob<Spanner>`.
    pub fn unsmob(v: Value) -> Option<Spanner> {
        Grob::unsmob(v).and_then(Grob::as_spanner)
    }

    pub fn grob(self) -> &'static Grob {
        self.0
    }

    fn data(&self) -> &'static SpannerData {
        self.0.spanner_data().expect("spanner")
    }

    /// `clone ()`.
    pub fn clone_spanner(self) -> Spanner {
        self.0.clone_grob().as_spanner().expect("spanner")
    }

    pub fn original(self) -> Option<Spanner> {
        // A spanner is only ever cloned from a spanner.
        self.0.original().and_then(Grob::as_spanner)
    }

    /// `broken_intos_`: the pieces this spanner was broken into.
    pub fn broken_intos(self) -> Vec<Spanner> {
        self.data().broken_intos.borrow().clone()
    }

    /// Appends to `broken_intos_`.
    pub(super) fn push_broken_into(self, piece: Spanner) {
        self.data().broken_intos.borrow_mut().push(piece);
    }

    /// Breaks the spanner into one piece for each system it crosses.
    pub fn do_break_processing(self) -> R<()> {
        let left = self.get_bound(LEFT)?;
        let right = self.get_bound(RIGHT)?;

        let (Some(left), Some(right)) = (left, right) else { return Ok(()) };
        if !self.is_live() {
            return Ok(());
        }

        if get_system(self)?.is_some() || self.is_broken() {
            return Ok(());
        }

        if left == right {
            // A spanner on a single column is broken all the same, since
            // it may be the parent of another grob.
            for d in [LEFT, RIGHT] {
                match left.find_prebroken_piece(d) {
                    None => self.programming_error("no broken bound"),
                    Some(bound) => {
                        if bound.get_system()?.is_some() {
                            let span = self.clone_spanner();
                            span.set_bound(LEFT, bound.grob())?;
                            span.set_bound(RIGHT, bound.grob())?;

                            let system = system_of_piece(span)?;
                            system.typeset_grob(span.grob())?;
                            self.push_broken_into(span);
                        }
                    }
                }
            }
        } else {
            let Some(root) = get_root_system(self.0) else {
                return null_dereference("Spanner::do_break_processing", "a spanner whose Y ancestors do not end in a system");
            };
            let mut break_points = root.broken_col_range(left, right)?;

            break_points.insert(0, left);
            break_points.push(right);

            let mut parent_rank_slice = RankInterval::longest();

            // A piece must lie within what the parent spanners span.
            for a in Axis::BOTH {
                if let Some(parent) = self.get_parent(a).and_then(Grob::as_spanner) {
                    parent_rank_slice.intersect(parent.spanned_column_rank_interval()?);
                }
            }

            for i in 1..break_points.len() {
                let mut bounds = [Some(break_points[i - 1]), Some(break_points[i])];
                for d in [LEFT, RIGHT] {
                    let bound = bounds[drul_index(d)].expect("break point");
                    if bound.get_system()?.is_none() {
                        bounds[drul_index(d)] = bound.find_prebroken_piece(-d);
                    }
                }

                let [Some(bound_left), Some(bound_right)] = bounds else {
                    self.programming_error("bounds of this piece aren't breakable.");
                    continue;
                };

                let mut ok = parent_rank_slice.contains(column_rank(bound_left)?);
                ok = ok && parent_rank_slice.contains(column_rank(bound_right)?);

                if !ok {
                    self.programming_error(&format!(
                        "Spanner `{}' is not fully contained in parent spanner.  Ignoring orphaned part",
                        self.name()
                    ));
                    continue;
                }

                let span = self.clone_spanner();
                span.set_bound(LEFT, bound_left.grob())?;
                span.set_bound(RIGHT, bound_right.grob())?;

                if bound_left.get_system()?.is_none()
                    || bound_right.get_system()?.is_none()
                    || bound_left.get_system()? != bound_right.get_system()?
                {
                    self.programming_error("bounds of spanner are invalid");
                    span.suicide();
                } else if let Some(system) = bound_left.get_system()? {
                    system.typeset_grob(span.grob())?;
                    self.push_broken_into(span);
                }
            }
        }

        let mut ranked = Vec::new();
        for piece in self.broken_intos() {
            ranked.push((system_of_piece(piece)?.get_rank(), piece));
        }
        // `Spanner::less`
        cxx_sort::sort_by_less(&mut ranked, |a, b| a.0 < b.0);
        let sorted: Vec<Spanner> = ranked.into_iter().map(|(_, piece)| piece).collect();
        for (i, piece) in sorted.iter().enumerate().rev() {
            piece.data().break_index.set(i);
        }
        *self.data().broken_intos.borrow_mut() = sorted;
        Ok(())
    }

    /// The position of this piece among the pieces of its original.
    pub fn get_break_index(self) -> usize {
        self.data().break_index.get()
    }

    /// The bound in direction `d`.  A sticky spanner without bounds of its
    /// own has those of its host: the engravers of the host may set them
    /// as late as when they finalise.
    pub fn get_bound(self, d: Direction) -> R<Option<Item>> {
        if let Some(b) = self.data().spanned_drul[drul_index(d)].get() {
            return Ok(Some(b));
        } else if self.internal_has_interface(sym!("sticky-grob-interface")) {
            match Spanner::unsmob(self.get_object(sym!("sticky-host"))?) {
                Some(sp) => return sp.get_bound(d),
                None => self.programming_error("sticky spanner's host is not a spanner"),
            }
        }
        Ok(None)
    }

    /// Both bounds, left first.
    pub fn get_bounds(self) -> R<[Option<Item>; 2]> {
        Ok([self.get_bound(LEFT)?, self.get_bound(RIGHT)?])
    }

    /// Moves the bounds that are on no system to their broken pieces.
    pub fn set_my_columns(self) -> R<()> {
        for d in [LEFT, RIGHT] {
            let Some(b) = self.get_bound(d)? else {
                return null_dereference("Spanner::set_my_columns", "a spanner without a bound");
            };
            if b.get_system()?.is_none() {
                match b.find_prebroken_piece(-d) {
                    Some(piece) => self.set_bound(d, piece.grob())?,
                    None => return null_dereference("Spanner::set_bound", "a bound that is not broken"),
                }
            }
        }
        Ok(())
    }

    /// The time between the columns of the bounds.
    pub fn spanned_time(self) -> R<IntervalT<Moment>> {
        // C++ leaves the order of the two bound lookups open.
        let left = self.get_bound(LEFT)?;
        let right = self.get_bound(RIGHT)?;
        spanned_time_interval(left, right)
    }

    /// Makes `g` the bound in direction `d`.  The left bound also becomes
    /// the X parent, unless that is a spanner: the piece of a broken slur
    /// is positioned relative to the column after the break, not relative
    /// to the note column of the original.
    pub fn set_bound(self, d: Direction, g: &'static Grob) -> R<()> {
        // The grob in turn asks the spanner whether it accepts an item, or
        // a paper column, as its bound.
        if !g.internal_set_as_bound_of_spanner(self, d)? {
            self.programming_error(&format!("cannot set {} as bound of {}", g.name(), self.name()));
            return Ok(());
        }

        self.data().spanned_drul[drul_index(d)].set(g.as_item());

        // A system is not made a child of its column, which is its child.
        // A spanner as X parent is broken at line breaks as well, and
        // stays: MultiMeasureRestNumber needs it for its alignment.
        if d == LEFT && self.0.as_system().is_none() && self.get_x_parent().and_then(Grob::as_spanner).is_none() {
            self.set_x_parent(Some(g));
        }
        Ok(())
    }

    /// Virtual `accepts_as_bound_item`: every spanner but a system does.
    pub fn accepts_as_bound_item(self, _item: Item) -> bool {
        self.0.as_system().is_none()
    }

    /// Virtual `accepts_as_bound_paper_column`.  Spanners in general treat
    /// a paper column like any item; a system accepts nothing else.
    pub fn accepts_as_bound_paper_column(self, _col: PaperColumn) -> bool {
        true
    }

    /// The length of the spanner, taken from `X-positions`, or the `X`
    /// entries of `left-bound-info` and `right-bound-info`, or the
    /// positions of the bounds, in this order of preference.
    pub fn spanner_length(self) -> R<f64> {
        let mut lr = Interval::new(1.0, -1.0);
        let positions = self.get_property(sym!("X-positions"))?;
        if is_real_pair(positions) {
            lr = Interval::from_value(positions);
        }

        if lr.is_empty() {
            let bounds = [self.get_property(sym!("left-bound-info"))?, self.get_property(sym!("right-bound-info"))?];

            for d in [LEFT, RIGHT] {
                let info = bounds[drul_index(d)];
                assert_type(info.is_pair() || info.is_nil(), "ly_assoc_get", 2, info, "list")?;
                let x = assoc(sym!("X"), info).and_then(|h| h.as_pair()).map_or(Value::FALSE, |p| p.cdr());
                *lr.at_mut(d) = to_real(x, -d.sign());
            }
        }

        if lr.is_empty() {
            for d in [LEFT, RIGHT] {
                let Some(bound) = self.get_bound(d)? else {
                    return null_dereference("Spanner::spanner_length", "a spanner without a bound");
                };
                *lr.at_mut(d) = bound.relative_coordinate(None, Axis::X)?;
            }
        }

        if lr.is_empty() {
            self.programming_error("spanner with negative length");
        }

        Ok(lr.length())
    }

    /// The piece of this spanner on system `l`.
    pub fn find_broken_piece(self, l: System) -> R<Option<Spanner>> {
        let broken_intos = self.broken_intos();
        let Some(first) = broken_intos.first() else { return Ok(None) };
        let l_rank = l.get_rank();
        let first_rank = system_of_piece(*first)?.get_rank();
        if l_rank >= first_rank {
            let delta = l_rank - first_rank;
            if delta < broken_intos.len() {
                return Ok(Some(broken_intos[delta]));
            }
        }
        Ok(None)
    }

    /// The piece of the same original on the next (`RIGHT`) or previous
    /// (`LEFT`) system.
    pub fn broken_neighbor(self, d: Direction) -> Option<Spanner> {
        let orig = self.original()?;

        let k = self.get_break_index();
        let j = k as i32 + d.0;
        let broken_intos = orig.broken_intos();
        if j < 0 || j as usize >= broken_intos.len() {
            return None;
        }

        Some(broken_intos[j as usize])
    }

    /// Orders broken pieces by the rank of their systems.
    pub fn less(a: Spanner, b: Spanner) -> R<bool> {
        Ok(system_of_piece(a)?.get_rank() < system_of_piece(b)?.get_rank())
    }

    pub fn is_broken(self) -> bool {
        !self.data().broken_intos.borrow().is_empty()
    }

    /// The pure value cached for `sym` on a line from column rank `start`
    /// to `end`, if any.
    pub fn get_cached_pure_property(self, sym: Value, start: usize, end: usize) -> Option<Value> {
        let cache = self.data().pure_property_cache.get()?;
        hashtable::table_ref(cache, make_pure_property_cache_key(sym, start, end), Mode::Equal)
    }

    pub fn cache_pure_property(self, sym: Value, start: usize, end: usize, val: Value) {
        let data = self.data();
        let cache = match data.pure_property_cache.get() {
            Some(cache) => cache,
            None => {
                let cache = hashtable::make_table();
                data.pure_property_cache.set(Some(cache));
                cache
            }
        };
        hashtable::table_set(cache, make_pure_property_cache_key(sym, start, end), val, Mode::Equal);
    }
}

/// The rank of the column of a bound, which upstream takes for granted.
fn column_rank(bound: Item) -> R<usize> {
    match bound.get_column() {
        Some(col) => Ok(col.get_rank()),
        None => null_dereference("Item::get_column", "a bound of a spanner that is in no column"),
    }
}

/// Key of the pure property cache: `(name start . end)`, with the column
/// ranks at which the line starts and ends.
fn make_pure_property_cache_key(sym: Value, start: usize, end: usize) -> Value {
    Value::cons(sym, Value::cons(vsize_to_scm(start), vsize_to_scm(end)))
}

/// Sets the left bound if there is none yet, else the right one.  The
/// caller is to pass items in order from left to right.
pub fn add_bound_item(sp: Spanner, it: &'static Grob) -> R<()> {
    if sp.get_bound(LEFT)?.is_none() { sp.set_bound(LEFT, it) } else { sp.set_bound(RIGHT, it) }
}

fn spanner_arg(subr: &str, pos: usize, v: Value) -> R<Spanner> {
    match Spanner::unsmob(v) {
        Some(spanner) => Ok(spanner),
        None => type_error(subr, pos, v, "Spanner"),
    }
}

fn direction_arg(subr: &str, pos: usize, v: Value) -> R<Direction> {
    assert_type(Direction::is_scm(v), subr, pos, v, "direction")?;
    Ok(Direction::from_value(v))
}

/// The callbacks made with `MAKE_SCHEME_CALLBACK`; the Scheme procedure
/// of each is `ly:spanner::` plus its name with dashes.
impl Spanner {
    /// `Spanner::set_spacing_rods`: keeps the bounds of a spanner with
    /// `minimum-length` that far apart.
    pub fn set_spacing_rods(smob: Value) -> R {
        let me = spanner_arg("set_spacing_rods", 1, smob)?;
        let num_length = me.get_property(sym!("minimum-length"))?;
        let broken_length = me.get_property(sym!("minimum-length-after-break"))?;
        if number::is_number(num_length) || number::is_number(broken_length) {
            let root = get_root_system(me.grob());
            let bounds = me.get_bounds()?;
            let [Some(left), Some(right)] = bounds else { return Ok(Value::UNSPECIFIED) };

            let Some(root) = root else {
                return null_dereference("Spanner::set_spacing_rods", "a spanner whose Y ancestors do not end in a system");
            };
            let (Some(left_col), Some(right_col)) = (left.get_column(), right.get_column()) else {
                return null_dereference("System::broken_col_range", "a bound of a spanner that is in no column");
            };
            let cols = root.broken_col_range(*left_col, *right_col)?;

            if let (Some(first), Some(last)) = (cols.first(), cols.last()) {
                let mut distance = to_real(num_length, 0.0);
                missing::rod_add_to_cols(Some(left), first.find_prebroken_piece(LEFT), &mut distance)?;

                // The first rod may have changed the distance.  The length
                // after the break is applied on top of that, as the one
                // before the break is.
                if number::is_number(broken_length) {
                    distance += to_real(broken_length, 0.0) - to_real(num_length, 0.0);
                }
                missing::rod_add_to_cols(last.find_prebroken_piece(RIGHT), Some(right), &mut distance)?;
            }

            let mut distance = to_real(num_length, 0.0);
            missing::rod_add_to_cols(Some(left), Some(right), &mut distance)?;

            // Whether the right bound ends up broken is not known yet, so the
            // rod is added for its piece at the end of a line as well.  Only
            // one of the two columns is part of any given spacing problem.
            if let Some(left_pbp) = right.find_prebroken_piece(LEFT) {
                missing::rod_add_to_cols(Some(left), Some(left_pbp), &mut distance)?;
            }
        }

        Ok(Value::UNSPECIFIED)
    }

    /// `Spanner::calc_normalized_endpoints`: where this piece starts and ends
    /// on a scale from 0 to 1 over all pieces of the spanner.
    pub fn calc_normalized_endpoints(smob: Value) -> R {
        let me = spanner_arg("calc_normalized_endpoints", 1, smob)?;
        let mut result = Value::NIL;

        let orig = me.original().unwrap_or(me);

        if orig.is_broken() {
            let broken_intos = orig.broken_intos();
            let mut total_width = 0.0;
            let mut span_data = Vec::new();

            for piece in &broken_intos {
                span_data.push(piece.spanner_length()?);
            }

            let mut unnormalized_endpoints = Vec::new();

            for length in &span_data {
                unnormalized_endpoints.push(Interval::new(total_width, total_width + length));
                total_width += length;
            }

            for (i, endpoints) in unnormalized_endpoints.iter().enumerate() {
                let t = (*endpoints * (1.0 / total_width)).to_value();
                broken_intos[i].set_property(sym!("normalized-endpoints"), t)?;
                if me.get_break_index() == i {
                    result = t;
                }
            }
        } else {
            result = Value::cons(Value::real(0.0), Value::real(1.0));
            orig.set_property(sym!("normalized-endpoints"), result)?;
        }

        Ok(result)
    }

    /// `Spanner::bounds_width`: the positions of the bounds relative to the spanner.
    pub fn bounds_width(grob: Value) -> R {
        let me = spanner_arg("bounds_width", 1, grob)?;
        let (Some(lb), Some(rb)) = (me.get_bound(LEFT)?, me.get_bound(RIGHT)?) else {
            return null_dereference("Spanner::bounds_width", "a spanner without a bound");
        };
        let common = lb.common_refpoint(Some(rb.grob()), Axis::X);

        let mut w = Interval::new(lb.relative_coordinate(common, Axis::X)?, rb.relative_coordinate(common, Axis::X)?);

        w.translate(-me.relative_coordinate(common, Axis::X)?);

        Ok(w.to_value())
    }

    /// `Spanner::kill_zero_spanned_time`: removes a line or hairpin that
    /// starts a line without lasting any time there, as a glissando does whose
    /// second note is the first of the line.
    pub fn kill_zero_spanned_time(grob: Value) -> R {
        let me = spanner_arg("kill_zero_spanned_time", 1, grob)?;
        let Some(left) = me.get_bound(LEFT)? else {
            return null_dereference("Spanner::kill_zero_spanned_time", "a spanner without a left bound");
        };
        if left.break_status_dir() != CENTER {
            let mut moments = me.spanned_time()?;
            moments.left.grace_part = Rational::ZERO;
            if moments.length().compare(Moment::ZERO) == Ordering::Equal {
                me.suicide();
            }
        }

        Ok(Value::UNSPECIFIED)
    }
}

pub(crate) fn init() {
    prim!("ly:spanner::set-spacing-rods", 1, 0, false, |a| Spanner::set_spacing_rods(a[0]));
    prim!("ly:spanner::calc-normalized-endpoints", 1, 0, false, |a| Spanner::calc_normalized_endpoints(a[0]));
    prim!("ly:spanner::bounds-width", 1, 0, false, |a| Spanner::bounds_width(a[0]));
    prim!("ly:spanner::kill-zero-spanned-time", 1, 0, false, |a| Spanner::kill_zero_spanned_time(a[0]));

    prim!("ly:spanner-bound", 2, 1, false, |a| {
        let me = spanner_arg("ly_spanner_bound", 1, a[0])?;
        let dir = direction_arg("ly_spanner_bound", 2, a[1])?;
        Ok(match me.get_bound(dir)? {
            Some(bound) => bound.self_scm(),
            None => a.get(2).copied().filter(|v| !v.is_undefined()).unwrap_or(Value::NIL),
        })
    });
    prim!("ly:spanner-set-bound!", 3, 0, false, |a| {
        let me = spanner_arg("ly_spanner_set_bound_x", 1, a[0])?;
        let dir = direction_arg("ly_spanner_set_bound_x", 2, a[1])?;
        let it = item_arg("ly_spanner_set_bound_x", 3, a[2])?;
        me.set_bound(dir, it.grob())?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:spanner-broken-into", 1, 0, false, |a| {
        let me = spanner_arg("ly_spanner_broken_into", 1, a[0])?;
        let pieces: Vec<Value> = me.broken_intos().iter().map(|piece| piece.self_scm()).collect();
        Ok(Value::list(&pieces))
    });
    prim!("ly:spanner-broken-neighbor", 2, 0, false, |a| {
        let me = spanner_arg("ly_spanner_broken_neighbor", 1, a[0])?;
        let d = direction_arg("ly_spanner_broken_neighbor", 2, a[1])?;
        Ok(match me.broken_neighbor(d) {
            Some(neighbor) => neighbor.self_scm(),
            None => Value::FALSE,
        })
    });
    prim!("ly:spanner?", 1, 0, false, |a| Ok(Value::bool(Spanner::unsmob(a[0]).is_some())));
}
