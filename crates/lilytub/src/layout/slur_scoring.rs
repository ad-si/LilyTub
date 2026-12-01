//! The slur formatting problem: its input data, the candidate
//! configurations and the choice among them (lily/slur-scoring.cc,
//! lily/include/slur-scoring.hh).
//!
//! `Slur::calc_control_points`, which upstream defines in the same file, is
//! in `slur.rs` and calls [`calc_control_points`] here.

use std::cell::RefCell;
use std::cmp::Ordering;

use lilytub_scheme::{R, Value, error, sym};

use crate::geometry::{is_number_pair, minmax};
use crate::grob::{common_refpoint_of_array, has_interface, robust_relative_extent};
use crate::layout::directional_element_interface::{get_grob_direction, set_grob_direction};
use crate::layout::prelude::*;
use crate::layout::slur_configuration::SlurConfiguration;
use crate::layout::slur_score_parameters::SlurScoreParameters;
use crate::layout::{axis_group_interface, beam, note_column, slur, staff_symbol_referencer, stem};
use crate::midi::walker::PQueue;
use crate::misc::{contract, contract_sub_mul, linear_interpolate, normalize, round_halfway_up};
use crate::scm::is_rational;

// TODO (upstream):
//
// - curve around flag for y coordinate
//
// - short-cut: try a smaller region first.
//
// - handle non-visible stems better.
//
// - try to prune number of scoring criteria
//
// - take encompass-objects more into account when determining
// slur shape
//
// - calculate encompass scoring directly after determining slur shape.
//
// - optimize.

/// `std::max`: the first argument unless it is less than the second, also
/// if one of them is NaN.
pub(crate) fn cxx_max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::min`: the first argument unless the second is less.
pub(crate) fn cxx_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `printf ("%.2f")`.
pub(crate) fn format_2f(x: f64) -> String {
    if x.is_nan() {
        return if x.is_sign_negative() { "-nan".to_owned() } else { "nan".to_owned() };
    }
    format!("{x:.2}")
}

/// The error for a situation in which upstream dereferences a null pointer
/// or fails an assertion (and crashes): `function` is the upstream
/// function, `what` describes the object that is missing.
pub(crate) fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `Extra_collision_info`: potential collisions with non-notes.
#[derive(Clone, Copy, Debug)]
pub struct ExtraCollisionInfo {
    /// The place within X extents that we care about here, from -1..1
    pub idx: f64,
    pub extents: Box,

    /// configurable penalty, so accidentals can be treated specially.
    pub penalty: f64,

    /// the grob for the collision
    pub grob: Option<&'static Grob>,

    /// How collisions should be resolved. See #'avoid-slur grob property.
    pub type_: Value,
}

impl ExtraCollisionInfo {
    /// `Extra_collision_info::Extra_collision_info (Grob *, Real, Interval, Interval, Real)`.
    pub fn new(g: &'static Grob, idx: f64, x: Interval, y: Interval, p: f64) -> R<ExtraCollisionInfo> {
        Ok(ExtraCollisionInfo { idx, extents: Box::new(x, y), penalty: p, grob: Some(g), type_: g.get_property(sym!("avoid-slur"))? })
    }
}

impl Default for ExtraCollisionInfo {
    fn default() -> ExtraCollisionInfo {
        ExtraCollisionInfo { idx: 0.0, extents: Box::default(), penalty: 0.0, grob: None, type_: Value::NIL }
    }
}

/// `Encompass_info`: the notes that the slur covers.  This is the note
/// head most close to the slur, and possibly a stem.
#[derive(Clone, Copy, Debug, Default)]
pub struct EncompassInfo {
    pub x: f64,
    pub stem: f64,
    pub head: f64,
}

impl EncompassInfo {
    pub fn get_point(&self, dir: Direction) -> f64 {
        let mut y = Interval::EMPTY;
        y.add_point(self.stem);
        y.add_point(self.head);
        y.at(dir)
    }
}

/// `Bound_info`: the objects that are at the begin and end of a slur.
#[derive(Clone, Copy, Debug, Default)]
pub struct BoundInfo {
    pub stem_extent: Box,
    pub stem_dir: Direction,
    pub bound: Option<Item>,
    pub note_column: Option<&'static Grob>,
    pub slur_head: Option<&'static Grob>,
    pub staff: Option<&'static Grob>,
    pub stem: Option<Item>,
    pub flag: Option<Item>,
    pub slur_head_x_extent: Interval,
}

/// `Slur_score_state`: input data and scoring state for a single slur
/// formatting problem.
pub struct SlurScoreState {
    pub slur: Spanner,
    common: [Option<&'static Grob>; 2],
    pub valid: bool,
    pub edge_has_beams: bool,
    pub is_broken: bool,
    pub has_same_beam: bool,

    pub musical_dy: f64,
    pub note_columns: Vec<&'static Grob>,
    pub encompass_infos: Vec<EncompassInfo>,
    pub extra_encompass_infos: Vec<ExtraCollisionInfo>,

    pub dir: Direction,
    pub parameters: SlurScoreParameters,
    pub extremes: Drul<BoundInfo>,
    pub base_attachments: Drul<Offset>,
    /// The configurations are scored one step at a time while the state
    /// is read, which upstream does through pointers from a `const` state.
    pub configurations: Vec<RefCell<SlurConfiguration>>,
    pub staff_space: f64,
    pub line_thickness: f64,
    pub thickness: f64,
}

/// `spanner_less`: whether `s2` spans `s1` and more.
pub fn spanner_less(s1: Spanner, s2: Spanner) -> R<bool> {
    let rank = |s: Spanner, d: Direction| -> R<usize> {
        match s.get_bound(d)?.and_then(Item::get_column) {
            Some(column) => Ok(column.get_rank()),
            None => null_dereference("spanner_less", "a spanner bound that is in no column"),
        }
    };
    let mut b1 = Drul::new(0, 0);
    let mut b2 = Drul::new(0, 0);
    for d in [LEFT, RIGHT] {
        b1[d] = rank(s1, d)?;
        b2[d] = rank(s2, d)?;
    }

    Ok(b2[LEFT] <= b1[LEFT] && b2[RIGHT] >= b1[RIGHT] && (b2[LEFT] != b1[LEFT] || b2[RIGHT] != b1[RIGHT]))
}

/// `from_scm<Rational>` without a fallback, which fails for other values.
fn rational_of(v: Value) -> R<Rational> {
    if is_rational(v) { Ok(to_rational(v)) } else { error::wrong_type("inf?", 1, v) }
}

impl SlurScoreState {
    /// `Slur_score_state::Slur_score_state`, for the slur that `fill` is
    /// to be called with.  Upstream leaves the three lengths
    /// uninitialized.
    pub fn new(me: Spanner) -> SlurScoreState {
        SlurScoreState {
            slur: me,
            common: [None, None],
            valid: false,
            edge_has_beams: false,
            is_broken: false,
            has_same_beam: false,
            musical_dy: 0.0,
            note_columns: Vec::new(),
            encompass_infos: Vec::new(),
            extra_encompass_infos: Vec::new(),
            dir: CENTER,
            parameters: SlurScoreParameters::default(),
            extremes: Drul::default(),
            base_attachments: Drul::default(),
            configurations: Vec::new(),
            staff_space: 0.0,
            line_thickness: 0.0,
            thickness: 0.0,
        }
    }

    /// `common_[a]`: the common reference point of everything the slur
    /// looks at.
    pub fn common(&self, a: Axis) -> Option<&'static Grob> {
        self.common[a as usize]
    }

    /// `common_[a]` where upstream dereferences it.
    fn common_grob(&self, a: Axis, function: &str) -> R<&'static Grob> {
        match self.common(a) {
            Some(g) => Ok(g),
            None => null_dereference(function, "the common reference point of a slur"),
        }
    }

    /// `Slur_score_state::slur_direction`.  If a slur is broken across a
    /// line break, the direction of the post-break slur must be the same
    /// as the pre-break slur.
    pub fn slur_direction(&self) -> R<Direction> {
        let left_neighbor = self.slur.broken_neighbor(LEFT);

        if let Some(left_neighbor) = left_neighbor
            && left_neighbor.is_live()
        {
            return get_grob_direction(left_neighbor.grob());
        }

        let dir = get_grob_direction(self.slur.grob())?;

        if let Some(right_neighbor) = self.slur.broken_neighbor(RIGHT) {
            set_grob_direction(right_neighbor.grob(), dir)?;
        }

        Ok(dir)
    }

    /// `Slur_score_state::get_encompass_info`.
    pub fn get_encompass_info(&self, notecol: &'static Grob) -> R<EncompassInfo> {
        let stem = Grob::unsmob(notecol.get_object(sym!("stem"))?);
        let mut ei = EncompassInfo::default();

        let Some(stem) = stem else {
            ei.x = notecol.relative_coordinate(self.common(Axis::X), Axis::X)?;
            ei.stem = notecol.extent(self.common(Axis::Y), Axis::Y)?.at(self.dir);
            ei.head = ei.stem;
            return Ok(ei);
        };
        let stem_dir = get_grob_direction(stem)?;

        if let Some(head) = note_column::first_head(notecol)? {
            let head_ext = head.extent(self.common(Axis::X), Axis::X)?;
            // FIXME (upstream): Is there a better option than setting to 0?
            if head_ext.is_empty() {
                ei.x = 0.0;
            } else {
                ei.x = head_ext.center();
            }
        } else {
            ei.x = notecol.extent(self.common(Axis::X), Axis::X)?.center();
        }

        let Some(h) = stem::extremal_heads(stem)?[self.dir] else {
            ei.stem = notecol.extent(self.common(Axis::Y), Axis::Y)?.at(self.dir);
            ei.head = ei.stem;
            return Ok(ei);
        };

        ei.head = h.extent(self.common(Axis::Y), Axis::Y)?.at(self.dir);

        if stem_dir == self.dir && !stem.extent(Some(stem), Axis::Y)?.is_empty() {
            ei.stem = stem.extent(self.common(Axis::Y), Axis::Y)?.at(self.dir);
            if let Some(b) = stem::get_beam(stem)? {
                ei.stem = contract(stem_dir.sign() * 0.5, beam::get_beam_thickness(b.grob())?, ei.stem);
            }

            let x = stem.extent(self.common(Axis::X), Axis::X)?;
            ei.x = if x.is_empty() { stem.relative_coordinate(self.common(Axis::X), Axis::X)? } else { x.center() };
        } else {
            ei.stem = ei.head;
        }

        Ok(ei)
    }

    /// `Slur_score_state::get_bound_info`.
    pub fn get_bound_info(&self) -> R<Drul<BoundInfo>> {
        let mut extremes: Drul<BoundInfo> = Drul::default();

        let slur_dir = self.dir;

        for bound_dir in [LEFT, RIGHT] {
            let info = &mut extremes[bound_dir];
            let bound = self.slur.get_bound(bound_dir)?;
            info.bound = bound;
            let bound_grob = bound.map(Item::grob);
            if has_interface(bound_grob, sym!("note-column-interface")) {
                let note_col = bound_grob.expect("a grob with an interface");
                info.note_column = Some(note_col);
                let stem = note_column::get_stem(note_col)?;
                info.stem = stem;
                let flag = note_column::get_flag(note_col)?;
                info.flag = flag;

                if let Some(stem) = stem {
                    info.stem_dir = get_grob_direction(stem.grob())?;

                    for ax in Axis::BOTH {
                        let mut s = stem.extent(self.common(ax), ax)?;
                        if let Some(flag) = flag {
                            s.unite(flag.extent(self.common(ax), ax)?);
                        }
                        if s.is_empty() {
                            // do not issue warning. This happens for rests and
                            // whole notes.
                            s = Interval::new(0.0, 0.0) + stem.relative_coordinate(self.common(ax), ax)?;
                        }
                        info.stem_extent[ax] = s;
                    }

                    info.slur_head = stem::extremal_heads(stem.grob())?[slur_dir];
                } else {
                    info.slur_head = note_column::extremal_heads(note_col)?[slur_dir];
                }

                if info.slur_head.is_none() {
                    info.slur_head = note_column::get_rest(note_col)?;
                }
            } else if has_interface(bound_grob, sym!("note-head-interface")) {
                info.slur_head = bound_grob;
            }

            if let Some(slur_head) = info.slur_head {
                info.slur_head_x_extent = slur_head.extent(self.common(Axis::X), Axis::X)?;
                info.staff = staff_symbol_referencer::get_staff_symbol(slur_head)?;
            }
        }

        Ok(extremes)
    }

    /// `Slur_score_state::fill`.
    pub fn fill(&mut self) -> R<()> {
        let me = self.slur;
        self.note_columns = pointer_group_interface::extract_grob_set(Some(me.grob()), sym!("note-columns"))?.into_vec();

        if self.note_columns.is_empty() {
            me.suicide();
            return Ok(());
        }

        slur::replace_breakable_encompass_objects(me.grob())?;
        self.staff_space = staff_symbol_referencer::staff_space(me.grob())?;
        let Some(layout) = me.layout() else {
            return null_dereference("Slur_score_state::fill", "the layout of a slur");
        };
        self.line_thickness = layout.get_dimension(sym!("line-thickness"))?;
        self.thickness = me.get_property_real(sym!("thickness"), 1.0)? * self.line_thickness;

        self.dir = self.slur_direction()?;
        self.parameters.fill(me.grob())?;

        let columns = pointer_group_interface::extract_grob_set(Some(me.grob()), sym!("note-columns"))?.into_vec();
        let extra_objects = pointer_group_interface::extract_grob_set(Some(me.grob()), sym!("encompass-objects"))?;

        for a in Axis::BOTH {
            self.common[a as usize] = common_refpoint_of_array(&columns, Some(me.grob()), a);
            self.common[a as usize] = common_refpoint_of_array(&extra_objects, self.common[a as usize], a);

            for d in [LEFT, RIGHT] {
                // If bound is not in note-columns, we don't want to know about
                // its Y-position
                if a != Axis::Y {
                    let bound = me.get_bound(d)?;
                    self.common[a as usize] = self.common_grob(a, "Slur_score_state::fill")?.common_refpoint(bound.map(Item::grob), a);
                }
            }
        }

        self.extremes = self.get_bound_info()?;
        self.is_broken = !(self.extremes[LEFT].note_column.is_some() || self.extremes[LEFT].slur_head.is_some())
            || !(self.extremes[RIGHT].note_column.is_some() || self.extremes[RIGHT].slur_head.is_some());

        self.has_same_beam = match (self.extremes[LEFT].stem, self.extremes[RIGHT].stem) {
            (Some(left), Some(right)) => stem::get_beam(left.grob())? == stem::get_beam(right.grob())?,
            _ => false,
        };

        self.base_attachments = self.get_base_attachments()?;

        let mut end_ys = self.get_y_attachment_range()?;

        self.extra_encompass_infos = self.get_extra_encompass_infos()?;

        let mut additional_ys = Interval::new(0.0, 0.0);

        for info in &self.extra_encompass_infos {
            if info.extents[Axis::X].is_empty() {
                continue;
            }

            let y_place = linear_interpolate(
                info.extents[Axis::X].center(),
                self.base_attachments[RIGHT][Axis::X],
                self.base_attachments[LEFT][Axis::X],
                end_ys[RIGHT],
                end_ys[LEFT],
            );
            let encompass_place = info.extents[Axis::Y].at(self.dir);
            let grob = info.grob.expect("an extra encompass object");
            if info.type_ == sym!("inside")
                && minmax(self.dir, encompass_place, y_place) == encompass_place
                && (!grob.internal_has_interface(sym!("key-signature-interface"))
                    && !grob.internal_has_interface(sym!("clef-interface"))
                    && !grob.internal_has_interface(sym!("time-signature-interface")))
            {
                for d in [LEFT, RIGHT] {
                    // Upstream compares the direction of the slur with LEFT,
                    // i.e. with DOWN.
                    *additional_ys.at_mut(d) = minmax(
                        self.dir,
                        additional_ys.at(d),
                        self.dir.sign()
                            * contract(
                                y_place - encompass_place,
                                normalize(
                                    info.extents[Axis::X].center(),
                                    self.base_attachments[RIGHT][Axis::X],
                                    self.base_attachments[LEFT][Axis::X],
                                ) + if self.dir == LEFT { 0.0 } else { -1.0 },
                                self.parameters.encompass_object_range_overshoot,
                            ),
                    );
                }
            }
        }

        for d in [LEFT, RIGHT] {
            end_ys[d] += additional_ys.at(d);
        }

        self.configurations = self.enumerate_attachments(end_ys)?;
        for i in 0..self.note_columns.len() {
            let info = self.get_encompass_info(self.note_columns[i])?;
            self.encompass_infos.push(info);
        }

        self.valid = true;

        self.musical_dy = 0.0;
        for d in [LEFT, RIGHT] {
            if !self.is_broken
                && let Some(slur_head) = self.extremes[d].slur_head
            {
                self.musical_dy = contract(d.sign(), slur_head.relative_coordinate(self.common(Axis::Y), Axis::Y)?, self.musical_dy);
            }
        }

        let has_beam = |stem: Option<Item>| -> R<bool> {
            match stem {
                Some(stem) => Ok(stem::get_beam(stem.grob())?.is_some()),
                None => Ok(false),
            }
        };
        self.edge_has_beams = has_beam(self.extremes[LEFT].stem)? || has_beam(self.extremes[RIGHT].stem)?;

        if self.is_broken {
            self.musical_dy = 0.0;
        }
        Ok(())
    }

    /// `Slur_score_state::get_forced_configuration`: the index of the
    /// configuration whose ends are closest to `ys`, fully scored.
    pub fn get_forced_configuration(&self, ys: Interval) -> R<usize> {
        let mut best: Option<usize> = None;
        let mut mindist = 1e6;
        for (i, conf) in self.configurations.iter().enumerate() {
            let conf = conf.borrow();
            let d = (conf.attachment[LEFT][Axis::Y] - ys.at(LEFT)).abs() + (conf.attachment[RIGHT][Axis::Y] - ys.at(RIGHT)).abs();
            if d < mindist {
                best = Some(i);
                mindist = d;
            }
        }

        let Some(best) = best else {
            return null_dereference("Slur_score_state::get_forced_configuration", "the slur configuration closest to the positions");
        };
        while !self.configurations[best].borrow().done() {
            self.configurations[best].borrow_mut().run_next_scorer(self)?;
        }

        if mindist > 1e5 {
            warn::programming_error("cannot find quant", "");
        }

        Ok(best)
    }

    /// `Slur_score_state::get_best_curve`: the index of the configuration
    /// with the lowest score.  Only the configuration that is in the lead
    /// is scored further, so most are never scored completely.
    pub fn get_best_curve(&self) -> R<usize> {
        // `std::priority_queue` with `Slur_configuration_less`.  Which of
        // several configurations with the same score comes first depends
        // on the heap algorithms; `PQueue` has those of the reference
        // build.  The score of a configuration changes only while it is
        // out of the queue, so the queue holds copies of the scores.
        fn compare(l: &(f64, usize), r: &(f64, usize)) -> Ordering {
            l.0.partial_cmp(&r.0).unwrap_or(Ordering::Equal)
        }
        let mut queue: PQueue<(f64, usize)> = PQueue::new(compare);
        for (i, conf) in self.configurations.iter().enumerate() {
            queue.insert((conf.borrow().score(), i));
        }

        if queue.size() == 0 {
            return null_dereference("Slur_score_state::get_best_curve", "the best of no slur configurations");
        }
        loop {
            let best = queue.front().1;
            if self.configurations[best].borrow().done() {
                return Ok(best);
            }

            queue.delmin();
            self.configurations[best].borrow_mut().run_next_scorer(self)?;
            queue.insert((self.configurations[best].borrow().score(), best));
        }
    }

    /// `Slur_score_state::breakable_bound_extent`.
    pub fn breakable_bound_extent(&self, d: Direction) -> R<Interval> {
        let Some(bound) = self.slur.get_bound(d)? else {
            return null_dereference("Slur_score_state::breakable_bound_extent", "a bound of a slur");
        };
        let paper_col = bound.get_column();
        let mut ret = Interval::EMPTY;

        let extra_encompasses = pointer_group_interface::extract_grob_set(Some(self.slur.grob()), sym!("encompass-objects"))?;

        for g in extra_encompasses {
            if let Some(item) = g.as_item()
                && paper_col == item.get_column()
            {
                ret.unite(robust_relative_extent(item.grob(), self.common(Axis::X), Axis::X)?);
            }
        }

        Ok(ret)
    }

    /// `Slur_score_state::get_y_attachment_range`.
    ///
    /// TODO (upstream): should analyse encompasses to determine sensible
    /// region, and should limit slopes available.
    pub fn get_y_attachment_range(&self) -> R<Drul<f64>> {
        let mut end_ys = Drul::new(0.0, 0.0);
        let dir = self.dir.sign();
        let region_size = f64::from(self.parameters.region_size * self.dir.0);
        for d in [LEFT, RIGHT] {
            if let Some(note_column) = self.extremes[d].note_column {
                let nc_extent = note_column.extent(self.common(Axis::Y), Axis::Y)?;
                if nc_extent.is_empty() {
                    self.slur.warning("slur trying to encompass an empty note column.");
                } else {
                    end_ys[d] = dir
                        * cxx_max(
                            cxx_max(dir * (self.base_attachments[d][Axis::Y] + region_size), dir * (dir + nc_extent.at(self.dir))),
                            dir * self.base_attachments[-d][Axis::Y],
                        );
                }
            } else if self.extremes[d].slur_head.is_some() {
                // allow only minimal movement
                end_ys[d] = contract(0.3, dir, self.base_attachments[d][Axis::Y]);
            } else {
                end_ys[d] = self.base_attachments[d][Axis::Y] + region_size;
            }
        }

        Ok(end_ys)
    }

    /// `Slur_score_state::get_base_attachments`.
    pub fn get_base_attachments(&self) -> R<Drul<Offset>> {
        let mut base_attachment: Drul<Offset> = Drul::default();
        let dir = self.dir.sign();
        for d in [LEFT, RIGHT] {
            let stem = self.extremes[d].stem.map(Item::grob);
            let head = self.extremes[d].slur_head;

            let mut x = 0.0;
            let mut y = 0.0;
            if let Some(note_column) = self.extremes[d].note_column {
                // fixme (upstream): X coord should also be set in this case.
                let mut on_stem = false;
                if let Some(stem) = stem
                    && !stem::is_invisible(stem)?
                    && self.extremes[d].stem_dir == self.dir
                    && stem::get_beaming(stem, -d)? != 0
                    && let Some(beam) = stem::get_beam(stem)?
                {
                    // Upstream asks for the beam of the stem a second time
                    // here.
                    let beam_again = stem::get_beam(stem)?.unwrap_or(beam);
                    on_stem = !spanner_less(self.slur, beam_again)? || self.has_same_beam;
                }
                if on_stem {
                    y = self.extremes[d].stem_extent[Axis::Y].at(self.dir);
                } else if let Some(head) = head {
                    y = head.extent(self.common(Axis::Y), Axis::Y)?.at(self.dir);
                }
                y = contract(dir * 0.5, self.staff_space, y);

                y = self.move_away_from_staffline(y, head)?;

                let fh = note_column::first_head(note_column)?;
                x = match fh {
                    Some(fh) => fh.extent(self.common(Axis::X), Axis::X)?,
                    None => match self.extremes[d].bound {
                        Some(bound) => bound.extent(self.common(Axis::X), Axis::X)?,
                        None => return null_dereference("Slur_score_state::get_base_attachments", "a bound of a slur"),
                    },
                }
                .center();
                if !x.is_finite() {
                    x = note_column.extent(self.common(Axis::X), Axis::X)?.center();
                }
                if !y.is_finite() {
                    y = note_column.extent(self.common(Axis::Y), Axis::Y)?.center();
                }
            } else if let Some(head) = head {
                y = head.extent(self.common(Axis::Y), Axis::Y)?.linear_combination(0.5 * dir);

                // Don't "move_away_from_staffline" because that makes it
                // harder to recognize the specific attachment point
                x = head.extent(self.common(Axis::X), Axis::X)?.at(-d);
            }

            base_attachment[d] = Offset::new(x, y);
        }

        for d in [LEFT, RIGHT] {
            if self.extremes[d].note_column.is_none() && self.extremes[d].slur_head.is_none() {
                let mut ext = self.breakable_bound_extent(d)?;
                if ext.is_empty() {
                    let Some(bound) = self.extremes[d].bound else {
                        return null_dereference("Axis_group_interface::generic_bound_extent", "a bound of a slur");
                    };
                    ext = axis_group_interface::generic_bound_extent(
                        bound.grob(),
                        Some(self.common_grob(Axis::X, "Axis_group_interface::generic_bound_extent")?),
                        Axis::X,
                    )?;
                }
                let x = ext.at(-d);

                let col = if d == LEFT { self.note_columns[0] } else { *self.note_columns.last().expect("a slur with note columns") };

                let mut y;
                if self.extremes[-d].bound.map(Item::grob) != Some(col) {
                    y = robust_relative_extent(col, self.common(Axis::Y), Axis::Y)?.at(self.dir);
                    y = contract(dir * 0.5, self.staff_space, y);

                    // FIXME (upstream): dead code? NoteColumn doesn't have a
                    // direction defined.
                    if get_grob_direction(col)? == self.dir
                        && let Some(stem) = note_column::get_stem(col)?
                        && {
                            // Upstream asks for the stem a second time here.
                            let stem_again = note_column::get_stem(col)?.unwrap_or(stem);
                            !stem::is_invisible(stem_again.grob())?
                        }
                    {
                        y = contract_sub_mul(y, dir * 1.5, self.staff_space);
                    }
                } else {
                    y = base_attachment[-d][Axis::Y];
                }

                y = self.move_away_from_staffline(y, Some(col))?;

                base_attachment[d] = Offset::new(x, y);
            }
        }

        for d in [LEFT, RIGHT] {
            for a in Axis::BOTH {
                let b = &mut base_attachment[d][a];

                if !b.is_finite() {
                    warn::programming_error("slur attachment is inf/nan", "");
                    *b = 0.0;
                }
            }
        }

        Ok(base_attachment)
    }

    /// `Slur_score_state::move_away_from_staffline`.
    pub fn move_away_from_staffline(&self, mut y: f64, on_staff: Option<&'static Grob>) -> R<f64> {
        let Some(on_staff) = on_staff else { return Ok(y) };

        let Some(staff_symbol) = staff_symbol_referencer::get_staff_symbol(on_staff)? else { return Ok(y) };

        let pos = (y - staff_symbol.relative_coordinate(self.common(Axis::Y), Axis::Y)?) * 2.0 / self.staff_space;

        if (pos - round_halfway_up(pos)).abs() < 0.2 && staff_symbol_referencer::on_staff_line(on_staff, pos.round_ties_even() as i32)? {
            y += 1.5 * self.staff_space * self.dir.sign() / 10.0;
        }

        Ok(y)
    }

    /// `Slur_score_state::generate_avoid_offsets`.
    pub fn generate_avoid_offsets(&self) -> R<Vec<Offset>> {
        let mut avoid = Vec::new();
        let encompasses = &self.note_columns;
        let dir = self.dir.sign();

        for &col in encompasses {
            if self.extremes[LEFT].note_column == Some(col) || self.extremes[RIGHT].note_column == Some(col) {
                continue;
            }

            let inf = self.get_encompass_info(col)?;
            let y = dir * cxx_max(dir * inf.head, dir * inf.stem);

            avoid.push(Offset::new(inf.x, contract(dir, self.parameters.free_head_distance, y)));
        }

        let extra_encompasses = pointer_group_interface::extract_grob_set(Some(self.slur.grob()), sym!("encompass-objects"))?;
        for g in extra_encompasses {
            if g.internal_has_interface(sym!("slur-interface")) {
                let small_slur = g;
                let b = slur::get_curve(small_slur)?;

                let mut z = b.curve_point(0.5);
                z += Offset::new(
                    small_slur.relative_coordinate(self.common(Axis::X), Axis::X)?,
                    small_slur.relative_coordinate(self.common(Axis::Y), Axis::Y)?,
                );

                z[Axis::Y] = contract(dir, self.parameters.free_slur_distance, z[Axis::Y]);
                avoid.push(z);
            } else if g.get_property(sym!("avoid-slur"))? == sym!("inside") {
                let xe = g.extent(self.common(Axis::X), Axis::X)?;
                let ye = g.extent(self.common(Axis::Y), Axis::Y)?;

                if !xe.is_empty() && !ye.is_empty() {
                    avoid.push(Offset::new(xe.center(), ye.at(self.dir)));
                }
            }
        }
        Ok(avoid)
    }

    /// `Slur_score_state::generate_curves`.
    pub fn generate_curves(&self) -> R<()> {
        let r_0 = self.slur.get_property_real(sym!("ratio"), 0.33)?;
        let h_inf = self.staff_space * self.slur.get_property_real(sym!("height-limit"), 0.0)?;

        let avoid = self.generate_avoid_offsets()?;
        for conf in &self.configurations {
            conf.borrow_mut().generate_curve(self, r_0, h_inf, &avoid)?;
        }
        Ok(())
    }

    /// `Slur_score_state::enumerate_attachments`.
    pub fn enumerate_attachments(&self, end_ys: Drul<f64>) -> R<Vec<RefCell<SlurConfiguration>>> {
        let mut scores: Vec<RefCell<SlurConfiguration>> = Vec::new();
        let dir = self.dir.sign();

        let mut os: Drul<Offset> = Drul::default();
        os[LEFT] = self.base_attachments[LEFT];
        let minimum_length = self.staff_space * self.slur.get_property_real(sym!("minimum-length"), 2.0)?;

        // Deviation: with a slur that has no direction or no staff space
        // the loops below do not advance, and upstream runs until memory is
        // exhausted.
        let check_advance = || -> R<()> {
            if dir * (dir * self.staff_space / 2.0) > 0.0 {
                Ok(())
            } else {
                error::misc(
                    "Slur_score_state::enumerate_attachments",
                    "GNU LilyPond does not terminate for a slur without direction or staff space",
                    &[],
                )
            }
        };

        while dir * os[LEFT][Axis::Y] <= dir * end_ys[LEFT] {
            os[RIGHT] = self.base_attachments[RIGHT];

            while dir * os[RIGHT][Axis::Y] <= dir * end_ys[RIGHT] {
                let mut attach_to_stem = Drul::new(false, false);
                for d in [LEFT, RIGHT] {
                    os[d][Axis::X] = self.base_attachments[d][Axis::X];
                    if let Some(stem) = self.extremes[d].stem
                        && !stem::is_invisible(stem.grob())?
                        && self.extremes[d].stem_dir == self.dir
                    {
                        let mut stem_y = self.extremes[d].stem_extent[Axis::Y];
                        stem_y.widen(0.25 * self.staff_space);
                        if stem_y.contains(os[d][Axis::Y]) {
                            os[d][Axis::X] = contract_sub_mul(self.extremes[d].stem_extent[Axis::X].at(-d), d.sign(), 0.3);
                            attach_to_stem[d] = true;
                        } else if dir * self.extremes[d].stem_extent[Axis::Y].at(self.dir) < dir * os[d][Axis::Y]
                            && !self.extremes[d].stem_extent[Axis::X].is_empty()
                        {
                            os[d][Axis::X] = self.extremes[d].stem_extent[Axis::X].center();
                        }
                    }
                }

                let mut dz = os[RIGHT] - os[LEFT];
                if dz[Axis::X] < minimum_length || (dz[Axis::Y] / dz[Axis::X]).abs() > self.parameters.max_slope {
                    for d in [LEFT, RIGHT] {
                        if self.extremes[d].slur_head.is_some() && !self.extremes[d].slur_head_x_extent.is_empty() {
                            os[d][Axis::X] = self.extremes[d].slur_head_x_extent.center();
                            attach_to_stem[d] = false;
                        }
                    }
                }

                dz = (os[RIGHT] - os[LEFT]).direction();
                for d in [LEFT, RIGHT] {
                    if self.extremes[d].slur_head.is_some() && !attach_to_stem[d] {
                        // Horizontally move tilted slurs a little.  Move
                        // more for bigger tilts.
                        //
                        // TODO (upstream): parameter
                        os[d][Axis::X] -= dir * self.extremes[d].slur_head_x_extent.length() * dz[Axis::Y] / 3.0;
                    }
                }

                scores.push(RefCell::new(SlurConfiguration::new_config(&os, scores.len())));

                check_advance()?;
                os[RIGHT][Axis::Y] += dir * self.staff_space / 2.0;
            }

            check_advance()?;
            os[LEFT][Axis::Y] += dir * self.staff_space / 2.0;
        }

        Ok(scores)
    }

    /// `Slur_score_state::get_extra_encompass_infos`.
    pub fn get_extra_encompass_infos(&self) -> R<Vec<ExtraCollisionInfo>> {
        let encompasses = pointer_group_interface::extract_grob_set(Some(self.slur.grob()), sym!("encompass-objects"))?;
        let mut collision_infos = Vec::new();
        let dir = self.dir.sign();
        for &g in encompasses.iter().rev() {
            if g.internal_has_interface(sym!("slur-interface")) {
                let Some(small_slur) = g.as_spanner() else {
                    return null_dereference("Slur_score_state::get_extra_encompass_infos", "an encompassed slur that is no spanner");
                };
                let b = slur::get_curve(small_slur.grob())?;

                let relative = Offset::new(
                    small_slur.relative_coordinate(self.common(Axis::X), Axis::X)?,
                    small_slur.relative_coordinate(self.common(Axis::Y), Axis::Y)?,
                );

                for k in 0..3 {
                    let hdir = Direction(k - 1);

                    // Only take bound into account if small slur starts
                    // together with big slur.
                    if hdir != CENTER && small_slur.get_bound(hdir)? != self.slur.get_bound(hdir)? {
                        continue;
                    }

                    let mut z = b.curve_point(f64::from(k) / 2.0);
                    z += relative;

                    let mut yext = Interval::longest();
                    *yext.at_mut(self.dir) = z[Axis::Y] + dir * self.thickness * 1.0;

                    let mut xext = Interval::new(-1.0, 1.0);
                    xext = xext * (self.thickness * 2.0) + z[Axis::X];
                    let info = ExtraCollisionInfo::new(
                        small_slur.grob(),
                        hdir.sign(),
                        xext,
                        yext,
                        self.parameters.extra_object_collision_penalty,
                    )?;
                    collision_infos.push(info);
                }
            } else {
                let mut xe = g.extent(self.common(Axis::X), Axis::X)?;
                let mut ye = g.extent(self.common(Axis::Y), Axis::Y)?;
                if g.internal_has_interface(sym!("dots-interface")) {
                    ye.widen(0.2);
                }

                let mut xp = 0.0;
                let mut penalty = self.parameters.extra_object_collision_penalty;
                if g.internal_has_interface(sym!("accidental-interface")) {
                    penalty = self.parameters.accidental_collision;

                    let alt = rational_of(g.get_property(sym!("alteration"))?)?;
                    let scm_style = g.get_property(sym!("style"))?;
                    if !scm_style.is_symbol()
                        && !g.get_property_bool(sym!("parenthesized"))?
                        && !g.get_property_bool(sym!("restore-first"))?
                    {
                        // FLAT_ALTERATION, DOUBLE_FLAT_ALTERATION, SHARP_ALTERATION
                        // and NATURAL_ALTERATION of lily/pitch.cc.
                        if alt == Rational::new(-1, 2) || alt == Rational::from_int(-1) {
                            xp = LEFT.sign();
                        } else if alt == Rational::new(1, 2) {
                            xp = 0.5 * dir;
                        } else if alt == crate::pitch::NATURAL_ALTERATION {
                            xp = -dir;
                        }
                    }
                }

                ye.widen(self.thickness * 0.5);
                xe.widen(self.thickness * 1.0);
                let info = ExtraCollisionInfo::new(g, xp, xe, ye, penalty)?;
                collision_infos.push(info);
            }
        }

        Ok(collision_infos)
    }
}

/// `Slur::calc_control_points`.
pub fn calc_control_points(smob: Value) -> R {
    let Some(me) = Spanner::unsmob(smob) else {
        return null_dereference("Slur::calc_control_points", "a slur that is no spanner");
    };

    let mut state = SlurScoreState::new(me);
    state.fill()?;

    if !state.valid {
        return Ok(Value::NIL);
    }
    if state.configurations.is_empty() {
        me.warning("no viable slur configuration found");
        return Ok(Value::NIL);
    }

    state.generate_curves()?;

    let mut end_ys = me.get_property(sym!("positions"))?;
    let inspect_quants = me.get_property(sym!("inspect-quants"))?;
    let Some(layout) = me.layout() else {
        return null_dereference("Slur::calc_control_points", "the layout of a slur");
    };
    let mut debug_slurs = layout.lookup_variable(sym!("debug-slur-scoring")).is_some_and(to_bool);

    if is_number_pair(inspect_quants) {
        debug_slurs = true;
        end_ys = inspect_quants;
    }

    let best =
        if is_number_pair(end_ys) { state.get_forced_configuration(Interval::from_value(end_ys))? } else { state.get_best_curve()? };
    let best = state.configurations[best].borrow();

    if debug_slurs {
        let mut total = best.card();
        total += &format!(" TOTAL={} idx={}", format_2f(best.score()), best.index);
        me.set_property(sym!("annotation"), Value::string(total))?;
    }

    let mut controls = Value::NIL;
    for i in (0..4).rev() {
        let o = best.curve.control[i]
            - Offset::new(me.relative_coordinate(state.common(Axis::X), Axis::X)?, me.relative_coordinate(state.common(Axis::Y), Axis::Y)?);
        controls = Value::cons(o.to_value(), controls);
    }

    Ok(controls)
}
