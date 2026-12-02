//! Positions the ties of a chord: generates candidate configurations and
//! scores them (lily/tie-formatting-problem.cc,
//! lily/include/tie-formatting-problem.hh).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use lilytub_scheme::{R, Value, error, number, sym};

use crate::grob::extract_grob_set;
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::{cxx_max, cxx_min, null_dereference};
use crate::layout::tie_configuration::{TieConfiguration, TiesConfiguration};
use crate::layout::tie_details::TieDetails;
use crate::layout::tie_specification::TieSpecification;
use crate::layout::{axis_group_interface, rhythmic_head, semi_tie, staff_symbol_referencer, stem, tie};
use crate::misc::{contract, contract_mul_sub, contract_sub_mul, convex_amplifier, peak_around, round_halfway_up};

/// `Tie_configuration_map_key`: position, direction, left and right column rank.
pub type TieConfigurationMapKey = (i32, Direction, i32, i32);

/// `Tie_rank_and_dir`.
pub type TieRankAndDir = (usize, Direction);

/// `Tie_configuration_variation`: configurations to try in place of those
/// of a set of ties.  Upstream points at the configurations in the map of
/// the problem; here they are named by their keys.
#[derive(Clone, Debug, Default)]
pub struct TieConfigurationVariation {
    pub index_suggestion_pairs: Vec<(usize, TieConfigurationMapKey)>,
}

impl TieConfigurationVariation {
    pub fn add_suggestion(&mut self, index: usize, suggestion: TieConfigurationMapKey) {
        self.index_suggestion_pairs.push((index, suggestion));
    }
}

/// `boundary (v, dir, i)`: the `i`th element counted from the end in
/// direction `-dir`.
fn boundary<T>(v: &[T], dir: Direction, i: usize) -> &T {
    assert!(dir != CENTER, "boundary: no direction");
    &v[if dir == LEFT { i } else { v.len() - 1 - i }]
}

/// `Direction (Real)`: the sign bit decides for everything but zero.
fn direction_of_real(x: f64) -> Direction {
    if x != 0.0 { if x.is_sign_negative() { DOWN } else { UP } } else { CENTER }
}

/// `Direction (int)`.
fn direction_of_int(x: i32) -> Direction {
    Direction(x.signum())
}

/// `Tie_formatting_problem`.
pub struct TieFormattingProblem {
    chord_outlines: BTreeMap<TieRankAndDir, Skyline>,
    stem_extents: BTreeMap<TieRankAndDir, Box>,
    head_extents: BTreeMap<TieRankAndDir, Box>,
    head_positions: BTreeMap<usize, Slice>,

    dot_positions: BTreeSet<i32>,
    dot_x: Interval,
    specifications: Vec<TieSpecification>,
    use_horizontal_spacing: bool,

    /// Upstream fills this cache from `const` member functions.
    possibilities: RefCell<BTreeMap<TieConfigurationMapKey, TieConfiguration>>,

    x_refpoint: Option<&'static Grob>,
    y_refpoint: Option<&'static Grob>,

    pub details: TieDetails,
}

impl Default for TieFormattingProblem {
    fn default() -> TieFormattingProblem {
        TieFormattingProblem::new()
    }
}

impl TieFormattingProblem {
    /// `Tie_formatting_problem::Tie_formatting_problem`.
    pub fn new() -> TieFormattingProblem {
        TieFormattingProblem {
            chord_outlines: BTreeMap::new(),
            stem_extents: BTreeMap::new(),
            head_extents: BTreeMap::new(),
            head_positions: BTreeMap::new(),
            dot_positions: BTreeSet::new(),
            dot_x: Interval::EMPTY,
            specifications: Vec::new(),
            use_horizontal_spacing: true,
            possibilities: RefCell::new(BTreeMap::new()),
            x_refpoint: None,
            y_refpoint: None,
            details: TieDetails::new(),
        }
    }

    /// `details_.staff_symbol_referencer_`, which `Tie_details::from_grob`
    /// sets.
    fn staff_symbol_referencer(&self) -> R<&'static Grob> {
        match self.details.staff_symbol_referencer {
            Some(g) => Ok(g),
            None => null_dereference("Tie_formatting_problem", "the grob of the tie details"),
        }
    }

    /// The horizontal extent of a tied note head.  An omitted head
    /// (`\omit NoteHead`) has none, which gives NaN coordinates and fails
    /// upstream's assertion in `Building::precompute` (issue #6040), so
    /// it counts as a point at its position instead.
    fn head_x_extent(&self, head: &'static Grob) -> R<Interval> {
        let x = head.extent(self.x_refpoint, Axis::X)?;
        if !x.is_empty() {
            return Ok(x);
        }
        let position = head.relative_coordinate(self.x_refpoint, Axis::X)?;
        Ok(Interval::new(position, position))
    }

    /// `Tie_formatting_problem::print_ties_configuration`.
    pub fn print_ties_configuration(&self, ties: &TiesConfiguration) {
        for i in 0..ties.size() {
            let man_pos = if self.specifications[i].has_manual_position { "(M)" } else { "" };
            let man_dir = if self.specifications[i].has_manual_dir { "(M)" } else { "" };
            let dir = if ties[i].dir == UP { "up" } else { "dn" };

            print!("(P{}{}, {}{}) ", ties[i].position, man_pos, dir, man_dir);
        }
        println!();
    }

    /// `Tie_formatting_problem::get_attachment`.
    pub fn get_attachment(&self, y: f64, columns: Drul<i32>) -> Interval {
        let mut attachments = Interval::new(0.0, 0.0);

        for d in [LEFT, RIGHT] {
            match self.chord_outlines.get(&(columns[d] as usize, d)) {
                None => warn::programming_error("Cannot find chord outline", ""),
                Some(outline) => *attachments.at_mut(d) = outline.height(y),
            }
        }

        attachments
    }

    /// `Tie_formatting_problem::set_column_chord_outline`.
    pub fn set_column_chord_outline(&mut self, bounds: &[Item], dir: Direction, column_rank: usize) -> R<()> {
        let staff_space = staff_symbol_referencer::staff_space(bounds[0].grob())?;

        let mut boxes: Vec<Box> = Vec::new();
        let mut head_boxes: Vec<Box> = Vec::new();

        let mut stem: Option<&'static Grob> = None;
        for &bound in bounds {
            let head = bound.grob();
            if !head.internal_has_interface(sym!("note-head-interface")) {
                continue;
            }

            if stem.is_none() {
                stem = Grob::unsmob(head.get_object(sym!("stem"))?);
            }

            let p = staff_symbol_referencer::get_position(head)?;
            let y = Interval::new((p - 1.0) * 0.5 * staff_space, (p + 1.0) * 0.5 * staff_space);

            let x = self.head_x_extent(head)?;
            head_boxes.push(Box::new(x, y));
            boxes.push(Box::new(x, y));

            let dots = rhythmic_head::get_dots(head)?;
            if dir == LEFT
                && let Some(dots) = dots
            {
                let x = dots.extent(self.x_refpoint, Axis::X)?;
                let p = staff_symbol_referencer::get_position(dots.grob())? as i32;

                // TODO (upstream): shouldn't this use column-rank dependent key?
                self.dot_positions.insert(p);
                self.dot_x.unite(x);

                let mut y = dots.extent(Some(dots.grob()), Axis::Y)?;
                y.translate(f64::from(p) * staff_space * 0.5);

                boxes.push(Box::new(x, y));
            }
        }

        let key: TieRankAndDir = (column_rank, dir);

        if let Some(stem) = stem {
            if stem::is_normal_stem(stem)? {
                let mut x = Interval::EMPTY;
                x.add_point(stem.relative_coordinate(self.x_refpoint, Axis::X)?);
                x.widen(staff_space / 20.0); // ugh.
                let mut y = Interval::EMPTY;

                let stem_end_position = if stem::is_cross_staff(stem)? {
                    get_grob_direction(stem)?.sign() * f64::INFINITY
                } else if self.use_horizontal_spacing || stem::get_beam(stem)?.is_none() {
                    stem.extent(Some(stem), Axis::Y)?.at(get_grob_direction(stem)?)
                } else {
                    // May want to change this to the stem's pure height...
                    stem::head_positions(stem)?.at(get_grob_direction(stem)?) * staff_space * 0.5
                };

                y.add_point(stem_end_position);

                let stemdir = get_grob_direction(stem)?;
                y.add_point(stem::head_positions(stem)?.at(-stemdir) * staff_space * 0.5);

                // add extents of stem.
                boxes.push(Box::new(x, y));

                self.stem_extents.entry(key).or_default().unite(Box::new(x, y));

                if dir == LEFT {
                    let flag = stem::flag(stem)?;
                    if let Some(flag) = flag {
                        let commony = stem.common_refpoint(Some(flag), Axis::Y);
                        boxes.push(Box::new(flag.extent(self.x_refpoint, Axis::X)?, flag.extent(commony, Axis::Y)?));
                    }
                }
            } else {
                let Some(head) = stem::support_head(stem)? else {
                    return null_dereference("Tie_formatting_problem::set_column_chord_outline", "the support head of a stem");
                };

                // In case of invisible stem, don't pass x-center of heads.
                let x_center = self.head_x_extent(head)?.center();
                let mut x_ext = Interval::EMPTY;
                *x_ext.at_mut(-dir) = x_center;
                *x_ext.at_mut(dir) = f64::INFINITY * dir.sign();
                let mut y_ext = Interval::EMPTY;
                for head_box in &head_boxes {
                    y_ext.unite(head_box[Axis::Y]);
                }

                boxes.push(Box::new(x_ext, y_ext));
            }

            let heads = extract_grob_set(Some(stem), sym!("note-heads"))?;
            for head in heads {
                if !bounds.iter().any(|bound| bound.grob() == head) {
                    // other untied notes in the same chord.

                    let y = staff_symbol_referencer::extent_in_staff(head)?;
                    let x = head.extent(self.x_refpoint, Axis::X)?;
                    boxes.push(Box::new(x, y));
                }

                let acc = Grob::unsmob(head.get_object(sym!("accidental-grob"))?);
                if let Some(acc) = acc {
                    // trigger tie-related suicide
                    acc.get_property(sym!("after-line-breaking"))?;
                }

                if let Some(acc) = acc
                    && acc.is_live()
                    && dir == RIGHT
                {
                    boxes.push(Box::new(acc.extent(self.x_refpoint, Axis::X)?, staff_symbol_referencer::extent_in_staff(acc)?));
                }

                let position = staff_symbol_referencer::get_position(head)? as i32;
                self.head_positions.entry(column_rank).or_insert_with(Slice::empty).add_point(position);
            }
        }

        for updowndir in [DOWN, UP] {
            let mut x = Interval::EMPTY;
            let mut y = Interval::EMPTY;
            if !head_boxes.is_empty() {
                let b = *boundary(&head_boxes, updowndir, 0);
                x = b[Axis::X];
                // Upstream's `-dir / 2` is an integer division: always 0,
                // the centre.
                *x.at_mut(-dir) = b[Axis::X].linear_combination(f64::from(-dir.0 / 2));
                *y.at_mut(-updowndir) = b[Axis::Y].at(updowndir);
                *y.at_mut(updowndir) = updowndir.sign() * f64::INFINITY;
            }

            if !x.is_empty() {
                boxes.push(Box::new(x, y));
            }
        }

        let outline = Skyline::from_boxes(&boxes, Axis::Y, -dir).padded(self.details.skyline_padding);
        self.chord_outlines.insert(key, outline);
        if bounds[0].break_status_dir() != CENTER {
            let (Some(x_refpoint), Some(y_refpoint)) = (self.x_refpoint, self.y_refpoint) else {
                return null_dereference("Axis_group_interface::staff_extent", "the reference points of a tie");
            };
            let mut iv = axis_group_interface::staff_extent(bounds[0].grob(), Some(x_refpoint), Axis::X, y_refpoint, Axis::Y)?;
            if iv.is_empty() {
                iv.add_point(bounds[0].relative_coordinate(self.x_refpoint, Axis::X)?);
            }

            self.chord_outlines.entry(key).or_default().set_minimum_height(iv.at(-dir));
        } else {
            let mut x = Interval::EMPTY;
            for head_box in &head_boxes {
                x.unite(head_box[Axis::X]);
            }

            self.chord_outlines.entry(key).or_default().set_minimum_height(x.at(dir));
        }

        let head_extent = self.head_extents.entry(key).or_default();
        head_extent.set_empty();
        for head_box in &head_boxes {
            head_extent.unite(*head_box);
        }
        Ok(())
    }

    /// `Tie_formatting_problem::set_chord_outline`.
    pub fn set_chord_outline(&mut self, bounds: &[Item], dir: Direction) -> R<()> {
        let rank_of = |bound: Item| -> R<usize> {
            match bound.get_column() {
                Some(column) => Ok(column.get_rank()),
                None => null_dereference("Tie_formatting_problem::set_chord_outline", "the column of a tied note head"),
            }
        };
        let mut bound_ranks = Vec::with_capacity(bounds.len());
        for &bound in bounds {
            bound_ranks.push(rank_of(bound)?);
        }

        let mut ranks = bound_ranks.clone();
        ranks.sort_unstable();
        ranks.dedup();

        for rank in ranks {
            let col_items: Vec<Item> = bounds.iter().zip(&bound_ranks).filter(|&(_, &r)| r == rank).map(|(&bound, _)| bound).collect();

            self.set_column_chord_outline(&col_items, dir, rank)?;
        }
        Ok(())
    }

    /// `Tie_formatting_problem::from_tie`.
    pub fn from_tie(&mut self, tie: Spanner) -> R<()> {
        self.from_ties(&[tie])?;

        self.details.from_grob(tie.grob())
    }

    /// `Tie_formatting_problem::common_x_refpoint`.
    pub fn common_x_refpoint(&self) -> Option<&'static Grob> {
        self.x_refpoint
    }

    /// `Tie_formatting_problem::from_ties`.
    pub fn from_ties(&mut self, ties: &[Spanner]) -> R<()> {
        if ties.is_empty() {
            return Ok(());
        }

        let bound_of = |tie: Spanner, d: Direction| -> R<Item> {
            match tie.get_bound(d)? {
                Some(bound) => Ok(bound),
                None => null_dereference("Tie_formatting_problem::from_ties", "a bound of a tie"),
            }
        };

        self.x_refpoint = Some(ties[0].grob());
        self.y_refpoint = Some(ties[0].grob());
        for &tie in ties {
            let l = bound_of(tie, LEFT)?;
            let r = bound_of(tie, RIGHT)?;

            self.x_refpoint = l.common_refpoint(self.x_refpoint, Axis::X);
            self.x_refpoint = r.common_refpoint(self.x_refpoint, Axis::X);

            if l.break_status_dir() == CENTER {
                self.y_refpoint = l.common_refpoint(self.y_refpoint, Axis::Y);
            }
            if r.break_status_dir() == CENTER {
                self.y_refpoint = r.common_refpoint(self.y_refpoint, Axis::Y);
            }
        }

        self.details.from_grob(ties[0].grob())?;

        for d in [LEFT, RIGHT] {
            let mut bounds: Vec<Item> = Vec::new();

            for &tie in ties {
                let mut it = bound_of(tie, d)?;
                if it.break_status_dir() != CENTER {
                    it = match it.get_column() {
                        Some(column) => column.item(),
                        None => return null_dereference("Tie_formatting_problem::from_ties", "the column of a bound of a tie"),
                    };
                }

                bounds.push(it);
            }

            self.set_chord_outline(&bounds, d)?;
        }

        for &tie in ties {
            let mut spec = TieSpecification::new();
            spec.from_grob(tie.grob())?;

            for d in [LEFT, RIGHT] {
                spec.note_head_drul[d] = tie::head(tie, d)?.map(Item::grob);
                spec.column_ranks[d] = tie::get_column_rank(tie, d)? as i32;
            }
            self.specifications.push(spec);
        }
        Ok(())
    }

    /// `Tie_formatting_problem::from_semi_ties`.
    pub fn from_semi_ties(&mut self, semi_ties: &[Item], head_dir: Direction) -> R<()> {
        if semi_ties.is_empty() {
            return Ok(());
        }

        self.use_horizontal_spacing = false;
        self.details.from_grob(semi_ties[0].grob())?;
        let mut heads: Vec<Item> = Vec::new();

        let mut column_rank = crate::grob::VPOS;
        for &semi_tie in semi_ties {
            let mut spec = TieSpecification::new();
            let head = semi_tie::head(semi_tie)?;

            if head.is_none() {
                warn::programming_error("LV tie without head?!", "");
            }

            if let Some(head) = head {
                spec.position = staff_symbol_referencer::get_position(head.grob())? as i32;
            }

            spec.from_grob(semi_tie.grob())?;

            spec.note_head_drul[head_dir] = head.map(Item::grob);
            column_rank = semi_tie::get_column_rank(semi_tie)?;
            spec.column_ranks = Drul::new(column_rank as i32, column_rank as i32);
            // `spec.from_grob` has failed already if there is no head.
            heads.extend(head);
            self.specifications.push(spec);
        }

        self.x_refpoint = Some(semi_ties[0].grob());
        self.y_refpoint = Some(semi_ties[0].grob());

        for semi_tie in semi_ties {
            self.x_refpoint = semi_tie.common_refpoint(self.x_refpoint, Axis::X);
            self.y_refpoint = semi_tie.common_refpoint(self.y_refpoint, Axis::Y);
        }
        for head in &heads {
            self.x_refpoint = head.common_refpoint(self.x_refpoint, Axis::X);
            self.y_refpoint = head.common_refpoint(self.y_refpoint, Axis::Y);
        }

        self.set_chord_outline(&heads, head_dir)?;

        let head_key: TieRankAndDir = (column_rank, head_dir);
        let open_key: TieRankAndDir = (column_rank, -head_dir);
        let extremal = self.chord_outlines.entry(head_key).or_default().max_height();

        let mut open_outline = Skyline::new(head_dir);
        open_outline.set_minimum_height(contract_sub_mul(extremal, head_dir.sign(), 1.5));
        self.chord_outlines.insert(open_key, open_outline);
        Ok(())
    }

    /// `Tie_formatting_problem::get_tie_specification`.
    pub fn get_tie_specification(&self, i: usize) -> TieSpecification {
        self.specifications[i]
    }

    /// `Tie_formatting_problem::get_configuration`: the key of the
    /// configuration, which is created if necessary.
    fn get_configuration(&self, pos: i32, dir: Direction, columns: Drul<i32>, tune_dy: bool) -> R<TieConfigurationMapKey> {
        let key: TieConfigurationMapKey = (pos, dir, columns[LEFT], columns[RIGHT]);

        if self.possibilities.borrow().contains_key(&key) {
            return Ok(key);
        }

        let conf = self.generate_configuration(pos, dir, columns, tune_dy)?;
        self.possibilities.borrow_mut().insert(key, conf);
        Ok(key)
    }

    /// The configuration that `get_configuration` returned the key of.
    fn configuration(&self, key: &TieConfigurationMapKey) -> TieConfiguration {
        self.possibilities.borrow().get(key).expect("a generated tie configuration").clone()
    }

    /// `Tie_formatting_problem::generate_configuration`.
    fn generate_configuration(&self, pos: i32, dir: Direction, columns: Drul<i32>, mut y_tune: bool) -> R<TieConfiguration> {
        let details = &self.details;
        let mut conf = TieConfiguration::new();
        conf.position = pos;
        conf.dir = dir;

        conf.column_ranks = columns;

        let y = f64::from(conf.position) * 0.5 * details.staff_space;

        if self.dot_positions.contains(&pos) {
            conf.delta_y = contract(dir.sign() * 0.25, details.staff_space, conf.delta_y);
            y_tune = false;
        }

        if y_tune
            && cxx_max(
                (self.get_head_extent(columns[LEFT], LEFT, Axis::Y).at(dir) - y).abs(),
                (self.get_head_extent(columns[RIGHT], RIGHT, Axis::Y).at(dir) - y).abs(),
            ) < 0.25
            && !staff_symbol_referencer::on_line(self.staff_symbol_referencer()?, pos)?
        {
            conf.delta_y =
                contract(dir.sign(), details.outer_tie_vertical_gap, self.get_head_extent(columns[LEFT], LEFT, Axis::Y).at(dir) - y);
        }

        if y_tune {
            conf.attachment_x = self.get_attachment(y + conf.delta_y, conf.column_ranks);
            let h = conf.height(details);

            // TODO (upstream):
            //
            // - should make sliding criterion, should flatten ties if
            //
            // - they're just the wrong (ie. touching line at top & bottom)
            // size.
            let mut staff_span = staff_symbol_referencer::staff_span(self.staff_symbol_referencer()?)?;
            staff_span.widen(-1.0);
            let within_staff = staff_span.contains(f64::from(pos));
            if self.head_positions_slice(columns[LEFT]).contains(pos)
                || self.head_positions_slice(columns[RIGHT]).contains(pos)
                || within_staff
            {
                if h < details.intra_space_threshold * 0.5 * details.staff_space {
                    if staff_symbol_referencer::on_line(self.staff_symbol_referencer()?, pos)? {
                        conf.delta_y = contract(dir.sign() * details.tip_staff_line_clearance * 0.5, details.staff_space, conf.delta_y);
                    } else if within_staff {
                        conf.center_tie_vertically(details);
                    }
                } else {
                    let top_y = contract(conf.dir.sign(), h, y + conf.delta_y);
                    let top_pos = top_y / (0.5 * details.staff_space);
                    let round_pos = round_halfway_up(top_pos) as i32;

                    // TODO (upstream): should use other variable?
                    let clearance = details.center_staff_line_clearance;
                    if (top_pos - f64::from(round_pos)).abs() < clearance
                        && staff_symbol_referencer::on_staff_line(self.staff_symbol_referencer()?, round_pos)?
                    {
                        let new_y = contract(clearance, conf.dir.sign(), f64::from(round_pos)) * 0.5 * details.staff_space;
                        conf.delta_y = new_y - top_y;
                    }
                }
            }
        }
        conf.attachment_x = self.get_attachment(y + conf.delta_y, conf.column_ranks);
        if conf.height(details) < details.intra_space_threshold * 0.5 * details.staff_space {
            // This is less sensible for long ties, since those are more
            // horizontal.
            let close_by = self.get_attachment(
                contract(dir.sign() * details.intra_space_threshold * 0.25, details.staff_space, y + conf.delta_y),
                conf.column_ranks,
            );

            conf.attachment_x.intersect(close_by);
        }

        conf.attachment_x.widen(-details.x_gap);

        if conf.column_span_length() != 0 {
            // avoid the stems that we attach to as well. We don't do this
            // for semities (span length = 0)
            //
            // It would be better to check D against HEAD-DIRECTION if
            // applicable.
            for d in [LEFT, RIGHT] {
                let y = contract(f64::from(conf.position) * details.staff_space, 0.5, conf.delta_y);
                if self.get_stem_extent(conf.column_ranks[d], d, Axis::X).is_empty()
                    || !self.get_stem_extent(conf.column_ranks[d], d, Axis::Y).contains(y)
                {
                    continue;
                }

                *conf.attachment_x.at_mut(d) = d.sign()
                    * cxx_min(
                        d.sign() * conf.attachment_x.at(d),
                        d.sign()
                            * contract_sub_mul(self.get_stem_extent(conf.column_ranks[d], d, Axis::X).at(-d), d.sign(), details.stem_gap),
                    );
            }
        }
        Ok(conf)
    }

    /// `Tie_formatting_problem::get_head_extent`.
    pub fn get_head_extent(&self, col: i32, d: Direction, a: Axis) -> Interval {
        match self.head_extents.get(&(col as usize, d)) {
            Some(extent) => extent[a],
            None => Interval::EMPTY,
        }
    }

    /// `Tie_formatting_problem::get_stem_extent`.
    pub fn get_stem_extent(&self, col: i32, d: Direction, a: Axis) -> Interval {
        match self.stem_extents.get(&(col as usize, d)) {
            Some(extent) => extent[a],
            None => Interval::EMPTY,
        }
    }

    /// `Tie_formatting_problem::score_aptitude`: how well the configuration
    /// suits the tie it is for.  With `ties_conf` (and the index of the tie
    /// in it) the demerits go there, else they are returned.
    fn score_aptitude(
        &self,
        conf: &TieConfiguration,
        spec: &TieSpecification,
        mut ties_conf: Option<&mut TiesConfiguration>,
        tie_idx: usize,
    ) -> R<f64> {
        let details = &self.details;
        let mut penalty = 0.0;
        let curve_y = contract(f64::from(conf.position) * details.staff_space, 0.5, conf.delta_y);
        let tie_y = f64::from(spec.position) * details.staff_space * 0.5;
        if direction_of_real(curve_y - tie_y) != conf.dir {
            let p = details.wrong_direction_offset_penalty;
            match ties_conf.as_deref_mut() {
                Some(ties_conf) => ties_conf.add_tie_score(p, tie_idx, "wrong dir"),
                None => penalty += p,
            }
        }

        {
            let relevant_dist = cxx_max((curve_y - tie_y).abs() - 0.5, 0.0);
            let p = details.vertical_distance_penalty_factor * convex_amplifier(1.0, 0.9, relevant_dist);
            match ties_conf.as_deref_mut() {
                Some(ties_conf) => ties_conf.add_tie_score(p, tie_idx, "vdist"),
                None => penalty += p,
            }
        }

        for d in [LEFT, RIGHT] {
            let Some(note_head) = spec.note_head_drul[d] else { continue };

            let head_x = self.head_x_extent(note_head)?;
            let dist = head_x.distance(conf.attachment_x.at(d));

            // TODO (upstream): flatten with log or sqrt.
            let p = details.horizontal_distance_penalty_factor * convex_amplifier(1.25, 1.0, dist);
            match ties_conf.as_deref_mut() {
                Some(ties_conf) => ties_conf.add_tie_score(p, tie_idx, if d == LEFT { "lhdist" } else { "rhdist" }),
                None => penalty += p,
            }
        }

        if let Some(ties_conf) = ties_conf
            && ties_conf.size() == 1
        {
            let mut stems: Drul<Option<&'static Grob>> = Drul::new(None, None);
            for d in [LEFT, RIGHT] {
                let Some(note_head) = spec.note_head_drul[d] else { continue };

                if let Some(stem) = Grob::unsmob(note_head.get_object(sym!("stem"))?)
                    && stem::is_normal_stem(stem)?
                {
                    stems[d] = Some(stem);
                }
            }

            let mut tie_stem_dir_ok = true;
            let mut tie_position_dir_ok = true;
            match (stems[LEFT], stems[RIGHT]) {
                (Some(left), None) => tie_stem_dir_ok = conf.dir != get_grob_direction(left)?,
                (None, Some(right)) => tie_stem_dir_ok = conf.dir != get_grob_direction(right)?,
                (Some(left), Some(right)) if get_grob_direction(left)? == get_grob_direction(right)? => {
                    tie_stem_dir_ok = conf.dir != get_grob_direction(left)?;
                }
                _ => {
                    if spec.position != 0 {
                        tie_position_dir_ok = conf.dir == direction_of_int(spec.position);
                    }
                }
            }

            if !tie_stem_dir_ok {
                ties_conf.add_score(details.same_dir_as_stem_penalty, "tie/stem dir");
            }
            if !tie_position_dir_ok {
                ties_conf.add_score(details.same_dir_as_stem_penalty, "tie/pos dir");
            }
        }

        Ok(penalty)
    }

    /// `Tie_formatting_problem::head_positions_slice`.
    fn head_positions_slice(&self, rank: i32) -> Slice {
        match self.head_positions.get(&(rank as usize)) {
            Some(slice) => *slice,
            None => Slice::empty(),
        }
    }

    /// `Tie_formatting_problem::score_configuration`: scores a
    /// configuration, i.e. how well these ties looks without regard to the
    /// note heads that they should connect to.
    fn score_configuration(&self, conf: &mut TieConfiguration) -> R<()> {
        if conf.is_scored() {
            return Ok(());
        }
        let details = &self.details;

        let length = conf.attachment_x.length();

        let length_penalty = peak_around(0.33 * details.min_length, details.min_length, length);
        conf.add_score(details.min_length_penalty_factor * length_penalty, "minlength");

        // Upstream's operator precedence: the staff space multiplies where
        // it was meant to divide.
        let tip_pos = contract(conf.delta_y / 0.5, details.staff_space, f64::from(conf.position));
        let tip_y = tip_pos * details.staff_space * 0.5;
        let height = conf.height(details);

        let top_y = contract(conf.dir.sign(), height, tip_y);
        let top_pos = 2.0 * top_y / details.staff_space;
        let round_top_pos = top_pos.round_ties_even();
        let mut staff_span = staff_symbol_referencer::staff_span(self.staff_symbol_referencer()?)?;
        if staff_symbol_referencer::on_line(self.staff_symbol_referencer()?, round_top_pos as i32)? && staff_span.at(UP) * 0.5 > top_y {
            conf.add_score(
                details.staff_line_collision_penalty
                    * peak_around(
                        0.1 * details.center_staff_line_clearance,
                        details.center_staff_line_clearance,
                        (top_pos - round_top_pos).abs(),
                    ),
                "line center",
            );
        }

        let rounded_tip_pos = tip_pos.round_ties_even() as i32;
        staff_span.widen(-1.0);
        if staff_symbol_referencer::on_line(self.staff_symbol_referencer()?, rounded_tip_pos)?
            && (self.head_positions_slice(conf.column_ranks[LEFT]).contains(rounded_tip_pos)
                || self.head_positions_slice(conf.column_ranks[RIGHT]).contains(rounded_tip_pos)
                || staff_span.contains(f64::from(rounded_tip_pos)))
        {
            conf.add_score(
                details.staff_line_collision_penalty
                    * peak_around(
                        0.1 * details.tip_staff_line_clearance,
                        details.tip_staff_line_clearance,
                        (tip_pos - tip_pos.round_ties_even()).abs(),
                    ),
                "tipline",
            );
        }

        if !self.dot_x.is_empty() {
            // use left edge?
            let x = self.dot_x.center();

            let b = conf.get_transformed_bezier(details);
            if b.control_point_extent(Axis::X).contains(x) {
                let y = b.get_other_coordinate(Axis::X, x);

                for &dot_pos in &self.dot_positions {
                    conf.add_score(
                        details.dot_collision_penalty
                            * peak_around(
                                0.1 * details.dot_collision_clearance,
                                details.dot_collision_clearance,
                                contract_mul_sub(f64::from(dot_pos) * details.staff_space, 0.5, y).abs(),
                            ),
                        "dot collision",
                    );
                }
            }
        }

        conf.set_scored();
        Ok(())
    }

    /// `Tie_formatting_problem::score_ties_aptitude`.
    fn score_ties_aptitude(&self, ties: &mut TiesConfiguration) -> R<()> {
        if ties.size() != self.specifications.len() {
            warn::programming_error("Huh? Mismatch between sizes.", "");
            return Ok(());
        }

        for i in 0..ties.size() {
            // The configuration is only read; the scores go to `ties`.
            let conf = ties[i].clone();
            self.score_aptitude(&conf, &self.specifications[i], Some(ties), i)?;
        }
        Ok(())
    }

    /// `Tie_formatting_problem::score_ties`.
    fn score_ties(&self, ties: &mut TiesConfiguration) -> R<()> {
        if ties.is_scored() {
            return Ok(());
        }

        self.score_ties_configuration(ties)?;
        self.score_ties_aptitude(ties)?;
        ties.set_scored();
        Ok(())
    }

    /// `Tie_formatting_problem::score_ties_configuration`.
    fn score_ties_configuration(&self, ties: &mut TiesConfiguration) -> R<()> {
        let details = &self.details;
        for i in 0..ties.size() {
            self.score_configuration(&mut ties[i])?;
            let score = ties[i].score();
            ties.add_tie_score(score, i, "conf");
        }

        let mut last_edge = 0.0;
        let mut last_center = 0.0;
        for i in 0..ties.size() {
            let b = ties[i].get_transformed_bezier(details);

            let center = b.curve_point(0.5)[Axis::Y];
            let edge = b.curve_point(0.0)[Axis::Y];

            if i != 0 {
                if edge <= last_edge {
                    ties.add_score(details.tie_column_monotonicity_penalty, "monotone edge");
                }
                if center <= last_center {
                    ties.add_score(details.tie_column_monotonicity_penalty, "monotone cent");
                }

                ties.add_score(
                    details.tie_tie_collision_penalty
                        * peak_around(
                            0.1 * details.tie_tie_collision_distance,
                            details.tie_tie_collision_distance,
                            (center - last_center).abs(),
                        ),
                    "tietie center",
                );
                ties.add_score(
                    details.tie_tie_collision_penalty
                        * peak_around(
                            0.1 * details.tie_tie_collision_distance,
                            details.tie_tie_collision_distance,
                            (edge - last_edge).abs(),
                        ),
                    "tietie edge",
                );
            }

            last_edge = edge;
            last_center = center;
        }

        if ties.size() > 1 {
            let length_symmetry = details.outer_tie_length_symmetry_penalty_factor
                * (ties.front().attachment_x.length() - ties.back().attachment_x.length()).abs();
            ties.add_score(length_symmetry, "length symm");

            let first_spec = &self.specifications[0];
            let last_spec = self.specifications.last().expect("a tie specification");
            let front_y = contract(f64::from(ties.front().position) * 0.5, details.staff_space, ties.front().delta_y);
            let back_y = contract(f64::from(ties.back().position) * 0.5, details.staff_space, ties.back().delta_y);
            let position_symmetry = details.outer_tie_vertical_distance_symmetry_penalty_factor
                * (contract_mul_sub(f64::from(first_spec.position) * 0.5, details.staff_space, front_y).abs()
                    - contract_mul_sub(f64::from(last_spec.position) * 0.5, details.staff_space, back_y).abs())
                .abs();
            ties.add_score(position_symmetry, "pos symmetry");
        }
        Ok(())
    }

    /// `Tie_formatting_problem::generate_ties_configuration`: generates
    /// with correct X-attachments and beziers, copying `delta_y` from
    /// `ties_config` if necessary.
    pub fn generate_ties_configuration(&mut self, ties_config: &TiesConfiguration) -> R<TiesConfiguration> {
        let mut copy = TiesConfiguration::new();
        for i in 0..ties_config.size() {
            let key = self.get_configuration(
                ties_config[i].position,
                ties_config[i].dir,
                ties_config[i].column_ranks,
                !self.specifications[i].has_manual_delta_y,
            )?;
            if self.specifications[i].has_manual_delta_y {
                // This changes the configuration in the map.
                let delta_y =
                    (self.specifications[i].manual_position - f64::from(ties_config[i].position)) * 0.5 * self.details.staff_space;
                self.possibilities.borrow_mut().get_mut(&key).expect("a generated tie configuration").delta_y = delta_y;
            }
            copy.push(self.configuration(&key));
        }

        Ok(copy)
    }

    /// `Tie_formatting_problem::generate_base_chord_configuration`.
    fn generate_base_chord_configuration(&mut self) -> R<TiesConfiguration> {
        let mut ties_config = TiesConfiguration::new();
        for spec in &self.specifications {
            let mut conf = TieConfiguration::new();
            if spec.has_manual_dir {
                conf.dir = spec.manual_dir;
            }
            if spec.has_manual_position {
                conf.position = round_halfway_up(spec.manual_position) as i32;
                if spec.has_manual_delta_y {
                    conf.delta_y = (spec.manual_position - f64::from(conf.position)) * 0.5 * self.details.staff_space;
                }
            } else {
                conf.position = spec.position;
            }

            conf.column_ranks = spec.column_ranks;
            ties_config.push(conf);
        }

        self.set_ties_config_standard_directions(&mut ties_config);
        for i in 0..ties_config.size() {
            // Upstream tests the manual position itself, not whether there
            // is one.
            if self.specifications[i].manual_position == 0.0 {
                ties_config[i].position += ties_config[i].dir.0;
            }
        }

        self.generate_ties_configuration(&ties_config)
    }

    /// `Tie_formatting_problem::find_best_variation`.
    fn find_best_variation(&mut self, base: &TiesConfiguration, vars: &[TieConfigurationVariation]) -> R<TiesConfiguration> {
        let mut best = base.clone();

        // This simply is 1-opt: we have K substitions, and we try applying
        // exactly every one for each.
        for var in vars {
            let mut variant = base.clone();
            for (index, suggestion) in &var.index_suggestion_pairs {
                variant[*index] = self.configuration(suggestion);
            }

            variant.reset_score();
            self.score_ties(&mut variant)?;

            if variant.score() < best.score() {
                best = variant;
            }
        }

        Ok(best)
    }

    /// `Tie_formatting_problem::generate_optimal_configuration`.
    pub fn generate_optimal_configuration(&mut self) -> R<TiesConfiguration> {
        let mut base = self.generate_base_chord_configuration()?;
        self.score_ties(&mut base)?;

        let mut vars = if self.specifications.len() > 1 {
            self.generate_collision_variations(&base)?
        } else {
            self.generate_single_tie_variations(&base)?
        };

        let mut best = self.find_best_variation(&base, &vars)?;

        if self.specifications.len() > 1 {
            vars = self.generate_extremal_tie_variations(&best)?;
            best = self.find_best_variation(&best, &vars)?;
        }
        Ok(best)
    }

    /// `Tie_formatting_problem::set_ties_config_standard_directions`.
    fn set_ties_config_standard_directions(&self, tie_configs: &mut TiesConfiguration) {
        if tie_configs.is_empty() {
            return;
        }

        if tie_configs.front().dir == CENTER {
            let size = tie_configs.size();
            let front = tie_configs.front_mut();

            if size == 1 {
                front.dir = direction_of_int(front.position);
            }

            if front.dir == CENTER {
                front.dir = if size > 1 { DOWN } else { self.details.neutral_direction };
            }
        }

        if tie_configs.back().dir == CENTER {
            tie_configs.back_mut().dir = UP;
        }

        // Seconds
        for i in 1..tie_configs.size() {
            let diff = f64::from(tie_configs[i].position - tie_configs[i - 1].position);

            let span_diff = f64::from(self.specifications[i].column_span() - self.specifications[i - 1].column_span());
            if span_diff != 0.0 && diff.abs() <= 2.0 {
                if span_diff > 0.0 {
                    tie_configs[i].dir = UP;
                } else if span_diff < 0.0 {
                    tie_configs[i - 1].dir = DOWN;
                }
            } else if diff.abs() <= 1.0 {
                if tie_configs[i - 1].dir == CENTER {
                    tie_configs[i - 1].dir = DOWN;
                }
                if tie_configs[i].dir == CENTER {
                    tie_configs[i].dir = UP;
                }
            }
        }

        for conf in tie_configs.iter_mut() {
            if conf.dir != CENTER {
                continue;
            }

            let mut position_dir = direction_of_int(conf.position);
            if position_dir == CENTER {
                position_dir = DOWN;
            }

            conf.dir = position_dir;
        }
    }

    /// `Tie_formatting_problem::generate_extremal_tie_variations`.
    fn generate_extremal_tie_variations(&self, ties: &TiesConfiguration) -> R<Vec<TieConfigurationVariation>> {
        let mut vars = Vec::new();
        for i in 1..=self.details.multi_tie_region_size {
            let mut configs: Drul<Option<TieConfigurationMapKey>> = Drul::new(None, None);
            for d in [DOWN, UP] {
                let config = if d == DOWN { ties.front() } else { ties.back() };
                if config.dir == d && !boundary(&self.specifications, d, 0).has_manual_position {
                    let mut var = TieConfigurationVariation::default();
                    let key = self.get_configuration(config.position + d.0 * i, d, config.column_ranks, true)?;
                    configs[d] = Some(key);
                    var.add_suggestion(if d == DOWN { 0 } else { ties.size() - 1 }, key);
                    vars.push(var);
                }
            }
            if let (Some(down), Some(up)) = (configs[DOWN], configs[UP]) {
                let mut var = TieConfigurationVariation::default();
                var.add_suggestion(0, down);
                var.add_suggestion(ties.size() - 1, up);
                vars.push(var);
            }
        }

        Ok(vars)
    }

    /// `Tie_formatting_problem::generate_single_tie_variations`.
    fn generate_single_tie_variations(&self, ties: &TiesConfiguration) -> R<Vec<TieConfigurationVariation>> {
        let mut vars = Vec::new();

        // Upstream reads beyond the end of its vectors here if there is no
        // tie, which happens for a semi-tie column without semi-ties.
        let Some(spec) = self.specifications.first() else {
            return null_dereference("Tie_formatting_problem::generate_single_tie_variations", "the first of no ties");
        };

        let mut sz = self.details.single_tie_region_size;
        if spec.has_manual_position {
            sz = 1;
        }
        for i in 0..sz {
            for d in [LEFT, RIGHT] {
                if i == 0 && ties[0].dir == d {
                    continue;
                }

                let p = ties[0].position + i * d.0;

                if !spec.has_manual_dir || d == spec.manual_dir {
                    let mut var = TieConfigurationVariation::default();
                    var.add_suggestion(0, self.get_configuration(p, d, spec.column_ranks, !spec.has_manual_delta_y)?);
                    vars.push(var);
                }
            }
        }
        Ok(vars)
    }

    /// `Tie_formatting_problem::generate_collision_variations`.
    fn generate_collision_variations(&self, ties: &TiesConfiguration) -> R<Vec<TieConfigurationVariation>> {
        let center_distance_tolerance = 0.25;
        let specs = &self.specifications;

        let mut vars = Vec::new();
        let mut last_center = 0.0;
        for i in 0..ties.size() {
            let b = ties[i].get_transformed_bezier(&self.details);

            let center = b.curve_point(0.5)[Axis::Y];

            if i != 0 {
                if center <= last_center + center_distance_tolerance {
                    if !specs[i].has_manual_dir {
                        let mut var = TieConfigurationVariation::default();
                        var.add_suggestion(
                            i,
                            self.get_configuration(
                                specs[i].position - ties[i].dir.0,
                                -ties[i].dir,
                                ties[i].column_ranks,
                                !specs[i].has_manual_delta_y,
                            )?,
                        );

                        vars.push(var);
                    }

                    if !specs[i - 1].has_manual_dir {
                        let mut var = TieConfigurationVariation::default();
                        var.add_suggestion(
                            i - 1,
                            self.get_configuration(
                                specs[i - 1].position - ties[i - 1].dir.0,
                                -ties[i - 1].dir,
                                specs[i - 1].column_ranks,
                                !specs[i - 1].has_manual_delta_y,
                            )?,
                        );

                        vars.push(var);
                    }

                    if i == 1 && !specs[i - 1].has_manual_position && ties[i - 1].dir == DOWN {
                        let mut var = TieConfigurationVariation::default();
                        var.add_suggestion(
                            i - 1,
                            self.get_configuration(
                                specs[i - 1].position - 1,
                                DOWN,
                                specs[i - 1].column_ranks,
                                !specs[i - 1].has_manual_delta_y,
                            )?,
                        );
                        vars.push(var);
                    }
                    // Upstream compares with the size, which the index
                    // never reaches: this variation is never made.
                    if i == ties.size() && !specs[i].has_manual_position && ties[i].dir == UP {
                        let mut var = TieConfigurationVariation::default();
                        var.add_suggestion(
                            i,
                            self.get_configuration(specs[i].position + 1, UP, specs[i].column_ranks, !specs[i].has_manual_delta_y)?,
                        );
                        vars.push(var);
                    }
                } else if self.dot_positions.contains(&ties[i].position) && !specs[i].has_manual_position {
                    let mut var = TieConfigurationVariation::default();
                    var.add_suggestion(
                        i,
                        self.get_configuration(
                            ties[i].position + ties[i].dir.0,
                            ties[i].dir,
                            ties[i].column_ranks,
                            !specs[i].has_manual_delta_y,
                        )?,
                    );
                    vars.push(var);
                }
            }

            last_center = center;
        }

        Ok(vars)
    }

    /// `Tie_formatting_problem::set_manual_tie_configuration`.
    pub fn set_manual_tie_configuration(&mut self, manual_configs: Value) -> R<()> {
        let mut k = 0;
        let mut s = manual_configs;
        while let Some(cell) = s.as_pair() {
            if k >= self.specifications.len() {
                break;
            }
            let entry = cell.car();
            if let Some(entry) = entry.as_pair() {
                let spec = &mut self.specifications[k];

                if number::is_number(entry.car()) {
                    spec.has_manual_position = true;
                    spec.manual_position = to_real(entry.car(), 0.0);
                    // TODO (upstream): check whether inexact? is an
                    // appropriate condition here
                    spec.has_manual_delta_y = !number::is_exact(entry.car());
                }

                if number::is_number(entry.cdr()) {
                    spec.has_manual_dir = true;
                    // `from_scm<int>` without a fallback.
                    spec.manual_dir = match number::to_i64(entry.cdr()) {
                        Some(n) if number::is_exact_integer(entry.cdr()) => Direction(n.signum() as i32),
                        _ => return error::wrong_type("scm_to_int", 1, entry.cdr()),
                    };
                }
            }
            k += 1;
            s = cell.cdr();
        }
        Ok(())
    }

    /// `Tie_formatting_problem::set_debug_scoring`.
    pub fn set_debug_scoring(&self, base: &TiesConfiguration) -> R<()> {
        let Some(layout) = self.x_refpoint.and_then(Grob::layout) else {
            return null_dereference("Tie_formatting_problem::set_debug_scoring", "the layout of the reference point of the ties");
        };
        if layout.lookup_variable(sym!("debug-tie-scoring")).is_some_and(to_bool) {
            for (i, spec) in self.specifications.iter().enumerate().take(base.size()) {
                let card = base.complete_tie_card(i);
                let Some(tie_grob) = spec.tie_grob else {
                    return null_dereference("Tie_formatting_problem::set_debug_scoring", "the grob of a tie specification");
                };
                tie_grob.set_property(sym!("annotation"), Value::string(card))?;
            }
        }
        Ok(())
    }
}
