//! lily/beam-quanting.cc (lily/include/beam-scoring-problem.hh)
//!
//! Chooses the vertical positions of the ends of a beam: candidate
//! positions ("quants") around a first estimate are scored by a series of
//! scorers, cheapest first, and the candidate with the fewest demerits wins.

use lilytub_scheme::{R, Value, error, number, sym};

use crate::cxx_sort;
use crate::grob::{common_refpoint_of_array, extract_grob_set, has_interface, robust_relative_extent};
use crate::layout::beam::{
    self, BeamSegment, beam_segment_less, bound_common_refpoint, direction_of, nonzero, null_dereference, sign, std_max, std_min,
};
use crate::layout::directional_element_interface::get_grob_direction;
use crate::layout::prelude::*;
use crate::layout::stem::StemInfo;
use crate::layout::{staff_symbol_referencer, stem};
use crate::misc::{IntervalMinefield, contract, contract_mul_sub, contract_sub_mul, minimise_least_squares};

// `enum Scorers`, ordered by increasing expensiveness.
const ORIGINAL_DISTANCE: i32 = 0;
const SLOPE_IDEAL: i32 = 1;
const SLOPE_MUSICAL: i32 = 2;
const SLOPE_DIRECTION: i32 = 3;
const HORIZONTAL_INTER: i32 = 4;
const FORBIDDEN: i32 = 5;
const STEM_LENGTHS: i32 = 6;
const COLLISIONS: i32 = 7;
const NUM_SCORERS: i32 = 8;

/// The increase from the front to the back of the pair.
fn delta(dr: &Drul<f64>) -> f64 {
    dr[RIGHT] - dr[LEFT]
}

/// `get_detail`: a number from the `details` alist.
pub fn get_detail(alist: Value, sym: Value, def: f64) -> f64 {
    match crate::general::assq(sym, alist).and_then(|entry| entry.as_pair()) {
        Some(entry) => to_real(entry.cdr(), def),
        None => def,
    }
}

/// `from_scm<double>` without a fallback (`scm_to_double`).
fn scm_to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::wrong_type("", 1, v),
    }
}

/// `%.2f` as C prints it.
fn format_f2(x: f64) -> String {
    if x.is_nan() {
        "nan".to_owned()
    } else if x.is_infinite() {
        if x < 0.0 { "-inf".to_owned() } else { "inf".to_owned() }
    } else {
        format!("{x:.2}")
    }
}

/// `round_halfway_up` (flower/libc-extension.cc).
fn round_halfway_up(x: f64) -> f64 {
    (x - 0.5).floor() + 1.0
}

/// `Beam_quant_parameters`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BeamQuantParameters {
    pub secondary_beam_demerit: f64,
    pub stem_length_demerit_factor: f64,
    pub region_size: f64,
    /// Threshold to combat rounding errors.
    pub beam_eps: f64,
    // Possibly ridiculous, but too short stems just won't do.
    pub stem_length_limit_penalty: f64,
    pub damping_direction_penalty: f64,
    pub musical_direction_factor: f64,
    pub hint_direction_penalty: f64,
    pub ideal_slope_factor: f64,
    pub round_to_zero_slope: f64,
    pub collision_penalty: f64,
    pub collision_padding: f64,
    pub horizontal_inter_quant_penalty: f64,
    pub stem_collision_factor: f64,
}

impl BeamQuantParameters {
    pub fn fill(&mut self, him: &'static Grob) -> R<()> {
        let details = him.get_property(sym!("details"))?;

        // General
        self.beam_eps = get_detail(details, sym!("beam-eps"), 1e-3);
        self.region_size = get_detail(details, sym!("region-size"), 2.0);

        // Forbidden quants.  For stems that are non-standard, the forbidden
        // beam quanting does not really work, so its importance decreases.
        self.secondary_beam_demerit = get_detail(details, sym!("secondary-beam-demerit"), 10.0)
            * (-8.0 * (1.0 - him.get_property_real(sym!("length-fraction"), 1.0)?).abs()).exp();
        self.stem_length_demerit_factor = get_detail(details, sym!("stem-length-demerit-factor"), 5.0);
        self.horizontal_inter_quant_penalty = get_detail(details, sym!("horizontal-inter-quant"), 500.0);

        self.stem_length_limit_penalty = get_detail(details, sym!("stem-length-limit-penalty"), 5000.0);
        self.damping_direction_penalty = get_detail(details, sym!("damping-direction-penalty"), 800.0);
        self.hint_direction_penalty = get_detail(details, sym!("hint-direction-penalty"), 20.0);
        self.musical_direction_factor = get_detail(details, sym!("musical-direction-factor"), 400.0);
        self.ideal_slope_factor = get_detail(details, sym!("ideal-slope-factor"), 10.0);
        self.round_to_zero_slope = get_detail(details, sym!("round-to-zero-slope"), 0.02);

        // Collisions
        self.collision_penalty = get_detail(details, sym!("collision-penalty"), 500.0);

        // For grace notes, beams get scaled down to 80%, but glyphs go down
        // to 63% (magstep -4 for accidentals).  To make the padding
        // commensurate with the glyph size for grace notes, the square of
        // the length fraction is taken, yielding a 64% decrease.
        let length_fraction = him.get_property_real(sym!("length-fraction"), 1.0)?;
        self.collision_padding = get_detail(details, sym!("collision-padding"), 0.5) * (length_fraction * length_fraction);
        self.stem_collision_factor = get_detail(details, sym!("stem-collision-factor"), 0.1);
        Ok(())
    }
}

/// Adds x if x is positive, |x| * fac if x is negative.
fn shrink_extra_weight(x: f64, fac: f64) -> f64 {
    x.abs() * if x < 0.0 { fac } else { 1.0 }
}

/// `Beam_configuration`: a candidate for the positions of the beam ends.
#[derive(Clone, Debug)]
pub struct BeamConfiguration {
    pub y: Drul<f64>,
    pub demerits: f64,
    pub score_card: String,
    pub next_scorer_todo: i32,
}

impl BeamConfiguration {
    pub fn done(&self) -> bool {
        self.next_scorer_todo >= NUM_SCORERS
    }

    pub fn add(&mut self, demerit: f64, reason: &str) {
        self.demerits += demerit;

        if demerit != 0.0 {
            self.score_card.push_str(&format!(" {reason} {}", format_f2(demerit)));
        }
    }

    pub fn new_config(start: Drul<f64>, offset: Drul<f64>) -> BeamConfiguration {
        // Quirk: the start is truncated to an integer.
        let y = Drul::new(f64::from(start[LEFT] as i32) + offset[LEFT], f64::from(start[RIGHT] as i32) + offset[RIGHT]);

        // This orders the sequence so that the combinations closest to
        // the ideal offset are tried first.
        let start_score = offset[RIGHT].abs() + offset[LEFT].abs();
        BeamConfiguration { y, demerits: start_score / 1000.0, score_card: String::new(), next_scorer_todo: ORIGINAL_DISTANCE + 1 }
    }
}

/// `std::priority_queue<Beam_configuration *, ..., Beam_configuration_less>`:
/// the configuration with the fewest demerits is on top.  Which of several
/// configurations with equal demerits is on top depends on the heap
/// algorithm, so this is the one of libc++ (LLVM 15 and later), which the
/// reference binary is built with: `push_heap` sifts up, `pop_heap` uses
/// Floyd's sift-down to a leaf followed by a sift-up.
struct ConfigQueue {
    heap: Vec<usize>,
}

impl ConfigQueue {
    /// `Beam_configuration_less`, inverted so that the heap is a min-heap.
    fn less(configs: &[BeamConfiguration], l: usize, r: usize) -> bool {
        configs[l].demerits > configs[r].demerits
    }

    /// `std::__sift_up` on the first `len` elements.
    fn sift_up(&mut self, configs: &[BeamConfiguration], len: usize) {
        if len > 1 {
            let mut parent = (len - 2) / 2;
            let mut last = len - 1;
            if ConfigQueue::less(configs, self.heap[parent], self.heap[last]) {
                let t = self.heap[last];
                loop {
                    self.heap[last] = self.heap[parent];
                    last = parent;
                    if parent == 0 {
                        break;
                    }
                    parent = (parent - 1) / 2;
                    if !ConfigQueue::less(configs, self.heap[parent], t) {
                        break;
                    }
                }
                self.heap[last] = t;
            }
        }
    }

    fn push(&mut self, configs: &[BeamConfiguration], config: usize) {
        self.heap.push(config);
        self.sift_up(configs, self.heap.len());
    }

    fn top(&self) -> usize {
        self.heap[0]
    }

    /// `std::pop_heap` followed by `pop_back`.
    fn pop(&mut self, configs: &[BeamConfiguration]) {
        let len = self.heap.len();
        if len > 1 {
            let top = self.heap[0];
            // `std::__floyd_sift_down`: moves the hole at the root down to a leaf.
            let mut hole = 0;
            let mut child = 0;
            loop {
                let mut child_i = 2 * child + 1;
                if child_i + 1 < len && ConfigQueue::less(configs, self.heap[child_i], self.heap[child_i + 1]) {
                    child_i += 1;
                }
                self.heap[hole] = self.heap[child_i];
                hole = child_i;
                child = child_i;
                if child > (len - 2) / 2 {
                    break;
                }
            }
            let last = len - 1;
            if hole == last {
                self.heap[hole] = top;
            } else {
                self.heap[hole] = self.heap[last];
                self.heap[last] = top;
                self.sift_up(configs, hole + 1);
            }
        }
        self.heap.pop();
    }
}

/// `Beam_collision`.
#[derive(Clone, Copy, Debug)]
pub struct BeamCollision {
    pub x: f64,
    pub y: Interval,
    pub base_penalty: f64,
    /// The Y position of the configuration is added to get actual offsets.
    pub beam_y: Interval,
}

/// Assuming `v` is not empty, picks a "reasonable" point inside `v`.
fn point_in_interval(v: Interval, dist: f64) -> f64 {
    if v.at(DOWN).is_infinite() {
        v.at(UP) - dist
    } else if v.at(UP).is_infinite() {
        v.at(DOWN) + dist
    } else {
        v.center()
    }
}

/// `set_minimum_dy`: if dy is smaller than the smallest quant, the
/// direction-sign penalties get absurd.
pub fn set_minimum_dy(me: &'static Grob, dy: &mut f64) -> R<()> {
    if *dy != 0.0 {
        let ss = staff_symbol_referencer::staff_space(me)?;
        let beam_thickness = beam::get_beam_thickness(me)? / ss;
        let slt = staff_symbol_referencer::line_thickness(me)? / ss;
        let sit = (beam_thickness - slt) / 2.0;
        let inter = 0.5;
        let hang = 1.0 - (beam_thickness - slt) / 2.0;

        *dy = f64::from(sign(*dy)) * std_max(dy.abs(), std_min(std_min(sit, inter), hang));
    }
    Ok(())
}

/// `is_concave_single_notes`.
///
/// A beam is concave when the middle notes get closer to the beam than
/// the left and right edge notes.  This is determined in two ways: by
/// looking at the positions of the middle notes, or by looking at the
/// deviation of the inside notes from the line connecting first and last.
pub fn is_concave_single_notes(positions: &[i32], beam_dir: Direction) -> bool {
    let first = positions[0];
    let last = positions[positions.len() - 1];
    let mut covering = Interval::EMPTY;
    covering.add_point(f64::from(first));
    covering.add_point(f64::from(last));

    let mut above = false;
    let mut below = false;

    // Notes above and below the interval covered by the first and the last note.
    let mut i = 1;
    while i + 1 < positions.len() {
        above = above || (f64::from(positions[i]) > covering.at(UP));
        below = below || (f64::from(positions[i]) < covering.at(DOWN));
        i += 1;
    }

    let mut concave = above && below;
    // A note as close or closer to the beam than begin and end, but the
    // note is reached in the opposite direction as the last-first dy.
    let dy = last - first;
    let closest = std::cmp::max(beam_dir.0 * last, beam_dir.0 * first);
    let mut i = 2;
    while !concave && i + 1 < positions.len() {
        let inner_dy = positions[i] - positions[i - 1];
        if inner_dy.signum() != dy.signum() && (beam_dir.0 * positions[i] >= closest || beam_dir.0 * positions[i - 1] >= closest) {
            concave = true;
        }
        i += 1;
    }

    let mut all_closer = true;
    let mut i = 1;
    while all_closer && i + 1 < positions.len() {
        all_closer = all_closer && (beam_dir.0 * positions[i] > closest);
        i += 1;
    }

    concave || all_closer
}

/// `calc_positions_concaveness`.
pub fn calc_positions_concaveness(positions: &[i32], beam_dir: Direction) -> f64 {
    let dy = f64::from(positions[positions.len() - 1] - positions[0]);
    let slope = dy / (positions.len() - 1) as f64;
    let mut concaveness = 0.0;
    let mut i = 1;
    while i + 1 < positions.len() {
        let line_y = contract(slope, i as f64, f64::from(positions[0]));
        concaveness += std_max(beam_dir.sign() * (f64::from(positions[i]) - line_y), 0.0);
        i += 1;
    }

    concaveness /= positions.len() as f64;

    // Normalize.  For dy = 0, the slope ends up as 0 anyway, so the
    // scaling of the concaveness does not matter much.
    if dy != 0.0 {
        concaveness /= dy.abs();
    }
    concaveness
}

/// `Beam_scoring_problem`: the parameters of a single beam, precomputed
/// to save time in scoring the individual configurations.
pub struct BeamScoringProblem {
    beam: Spanner,

    unquanted_y: Drul<f64>,
    align_broken_intos: bool,
    do_initial_slope_calculations: bool,

    staff_space: f64,
    beam_thickness: f64,
    line_thickness: f64,
    musical_dy: f64,
    normal_stem_count: usize,
    x_span: f64,

    // Stem computations.  The stem lengths are affine linear in YL and YR,
    // so two factors per stem are precomputed.  If YL == YR == 0, stem_y
    // may differ from 0.0 when the beam is cross-staff.
    stem_infos: Vec<StemInfo>,
    chord_start_y: Vec<f64>,
    head_positions: Vec<Interval>,
    beam_multiplicity: Vec<Slice>,
    is_normal: Vec<bool>,
    base_lengths: Vec<f64>,
    stem_xpositions: Vec<f64>,
    stem_ypositions: Vec<f64>,

    is_xstaff: bool,
    is_knee: bool,

    parameters: BeamQuantParameters,

    staff_radius: f64,
    edge_beam_counts: Drul<i32>,
    edge_dirs: Drul<Direction>,

    /// Half-open intervals of allowed positions for the beam, from close
    /// to the note head towards the stem end; used for quickly weeding out
    /// invalid configurations.
    quant_range: Drul<Interval>,
    max_beam_count: i32,
    length_fraction: f64,
    beam_translation: f64,
    collisions: Vec<BeamCollision>,
    segments: Vec<BeamSegment>,
}

impl BeamScoringProblem {
    /// `Beam_scoring_problem (Grob *me, Drul_array<Real> ys, bool)`.
    pub fn new(me: &'static Grob, ys: Drul<f64>, align_broken_intos: bool) -> R<BeamScoringProblem> {
        let Some(beam) = me.as_spanner() else {
            return null_dereference("Beam_scoring_problem::Beam_scoring_problem", "a beam that is not a spanner");
        };
        let mut problem = BeamScoringProblem {
            beam,
            unquanted_y: ys,
            align_broken_intos,
            do_initial_slope_calculations: false,
            staff_space: 0.0,
            beam_thickness: 0.0,
            line_thickness: 0.0,
            musical_dy: 0.0,
            normal_stem_count: 0,
            x_span: 0.0,
            stem_infos: Vec::new(),
            chord_start_y: Vec::new(),
            head_positions: Vec::new(),
            beam_multiplicity: Vec::new(),
            is_normal: Vec::new(),
            base_lengths: Vec::new(),
            stem_xpositions: Vec::new(),
            stem_ypositions: Vec::new(),
            is_xstaff: false,
            is_knee: false,
            parameters: BeamQuantParameters::default(),
            staff_radius: 0.0,
            edge_beam_counts: Drul::new(0, 0),
            edge_dirs: Drul::new(CENTER, CENTER),
            quant_range: Drul::new(Interval::EMPTY, Interval::EMPTY),
            max_beam_count: 0,
            length_fraction: 0.0,
            beam_translation: 0.0,
            collisions: Vec::new(),
            segments: Vec::new(),
        };

        problem.parameters.fill(me)?;
        problem.init_instance_variables(ys, align_broken_intos)?;
        if problem.do_initial_slope_calculations {
            problem.least_squares_positions()?;
            problem.slope_damping()?;
            problem.shift_region_to_valid();
        }
        Ok(problem)
    }

    fn y_at(&self, x: f64, p: &BeamConfiguration) -> f64 {
        p.y[LEFT] + x * delta(&p.y) / self.x_span
    }

    fn add_collision(&mut self, x: f64, mut y: Interval, score_factor: f64) {
        // Upstream used to screen for the quant range, but no more.
        let mut beam_y = Interval::EMPTY;

        for segment in &self.segments {
            if segment.horizontal.contains(x) {
                beam_y.add_point(f64::from(segment.vertical_count) * self.beam_translation);
            }
            if segment.horizontal.at(LEFT) > x {
                break;
            }
        }
        beam_y.widen(0.5 * self.beam_thickness);

        y *= 1.0 / self.staff_space;
        self.collisions.push(BeamCollision { x, y, base_penalty: score_factor, beam_y });
    }

    fn init_instance_variables(&mut self, ys: Drul<f64>, align_broken_intos: bool) -> R<()> {
        const SUBR: &str = "Beam_scoring_problem::init_instance_variables";
        let beam = self.beam;
        self.unquanted_y = ys;

        // If `ys` are finite, they are the starting points for the Y
        // positions of the ends of the beam, instead of the best fit
        // through the natural ends of the stems.  Otherwise, the initial
        // slope calculations are wanted.
        self.do_initial_slope_calculations = false;
        for d in [LEFT, RIGHT] {
            self.do_initial_slope_calculations |= !self.unquanted_y[d].is_finite();
        }

        // Calculations are relative to a unit-scaled staff, i.e. the
        // quants are divided by the current staff space.
        self.staff_space = staff_symbol_referencer::staff_space(beam.grob())?;
        self.beam_thickness = beam::get_beam_thickness(beam.grob())? / self.staff_space;
        self.line_thickness = staff_symbol_referencer::line_thickness(beam.grob())? / self.staff_space;
        self.max_beam_count = beam::get_beam_count(beam.grob())?;
        self.length_fraction = beam.get_property_real(sym!("length-fraction"), 1.0)?;
        // This is the least-squares DY, corrected for concave beams.
        self.musical_dy = beam.get_property_real(sym!("least-squares-dy"), 0.0)?;

        let mut beams: Vec<Spanner> = Vec::new();
        self.align_broken_intos = align_broken_intos;
        if self.align_broken_intos {
            match beam.original() {
                None => self.align_broken_intos = false,
                Some(orig) => {
                    let broken_intos = orig.broken_intos();
                    if broken_intos.is_empty() {
                        self.align_broken_intos = false;
                    } else {
                        beams.extend(broken_intos);
                    }
                }
            }
        }
        if !self.align_broken_intos {
            beams.push(beam);
        }

        // `x_span` is a single scalar, cumulatively summing the lengths of
        // all the segments the parent beam was broken into.
        self.x_span = 0.0;
        self.is_knee = false;
        self.normal_stem_count = 0;
        for this_beam in beams {
            let this = this_beam.grob();
            let stems = extract_grob_set(Some(this), sym!("stems"))?;
            let fake_collisions = extract_grob_set(Some(this), sym!("covered-grobs"))?;
            let mut collisions: Vec<&'static Grob> = Vec::new();

            for fake_collision in fake_collisions {
                if fake_collision.get_system()? == this.get_system()? {
                    collisions.push(fake_collision);
                }
            }

            let mut common = [common_refpoint_of_array(&stems, Some(this), Axis::X), common_refpoint_of_array(&stems, Some(this), Axis::Y)];
            let (x, y) = (Axis::X as usize, Axis::Y as usize);

            for d in [LEFT, RIGHT] {
                common[x] = bound_common_refpoint(this_beam, d, common[x])?;
            }

            // The positions of the end points of this beam segment,
            // including any overhangs.
            let x_pos = this.get_property_interval(sym!("X-positions"), Interval::new(0.0, 0.0))?;

            let edge_stems = Drul::new(beam::first_normal_stem(this)?, beam::last_normal_stem(this)?);

            let mut dirs_found = Drul::new(false, false);

            let my_y = this.relative_coordinate(common[y], Axis::Y)?;

            for &s in &stems {
                self.beam_multiplicity.push(stem::beam_multiplicity(s)?);
                self.head_positions.push(stem::head_positions(s)?);
                self.is_normal.push(stem::is_normal_stem(s)?);

                let mut si = stem::get_stem_info(s)?;
                // `Stem_info::scale`
                si.ideal_y *= 1.0 / self.staff_space;
                si.shortest_y *= 1.0 / self.staff_space;
                self.stem_infos.push(si);
                self.chord_start_y.push(stem::chord_start_y(s)?);
                dirs_found[si.dir] = true;

                let stem_end = beam::calc_stem_y(this, s, common, x_pos.at(LEFT), x_pos.at(RIGHT), CENTER, Interval::new(0.0, 0.0), 0)?;
                let stem_y = stem_end.stem_y;
                // French beaming is irrelevant for beam quanting.
                self.base_lengths.push(stem_y / self.staff_space);
                self.stem_xpositions.push(s.relative_coordinate(common[x], Axis::X)? - x_pos.at(LEFT) + self.x_span);
                self.stem_ypositions.push(s.relative_coordinate(common[y], Axis::Y)? - my_y);
                // (Upstream also tracks the X positions of the first and
                // the last normal stem here, but never uses them.)
            }

            self.edge_dirs = Drul::new(CENTER, CENTER);
            self.normal_stem_count += beam::normal_stem_count(this)?;
            if self.normal_stem_count != 0 {
                let (Some(first), Some(last)) = (self.stem_infos.first(), self.stem_infos.last()) else {
                    return null_dereference(SUBR, "the stems of a beam without stems");
                };
                self.edge_dirs = Drul::new(first.dir, last.dir);
            }

            self.is_xstaff = has_interface(common[y], sym!("align-interface"));
            self.is_knee |= dirs_found[DOWN] && dirs_found[UP];

            self.staff_radius = staff_symbol_referencer::staff_radius(this)?;
            let (Some(&first_stem), Some(&last_stem)) = (stems.first(), stems.last()) else {
                return null_dereference(SUBR, "the stems of a beam without stems");
            };
            self.edge_beam_counts =
                Drul::new(stem::beam_multiplicity(first_stem)?.length() + 1, stem::beam_multiplicity(last_stem)?.length() + 1);

            // TODO upstream: why is this divided by the staff space?
            self.beam_translation = beam::get_beam_translation(this)? / self.staff_space;

            for d in [LEFT, RIGHT] {
                self.quant_range[d] = Interval::longest();
                let Some(edge_stem) = edge_stems[d] else { continue };

                let stem_offset = edge_stem.relative_coordinate(common[y], Axis::Y)? - this.relative_coordinate(common[y], Axis::Y)?;
                let mut heads = stem::head_positions(edge_stem)? * 0.5 * self.staff_space;

                let ed = nonzero(self.edge_dirs[d], SUBR)?;
                heads.widen(contract(
                    self.beam_thickness,
                    0.5,
                    contract(0.5, self.staff_space, f64::from(self.edge_beam_counts[d] - 1) * self.beam_translation),
                ));
                *self.quant_range[d].at_mut(-ed) = heads.at(ed) + stem_offset;
            }

            self.segments = beam::get_beam_segments(this)?;
            cxx_sort::sort_by_less(&mut self.segments, beam_segment_less);
            for segment in &mut self.segments {
                segment.horizontal.translate(self.x_span - x_pos.at(LEFT));
            }

            // Upstream collects these in a std::unordered_set of pointers,
            // whose order of iteration varies from run to run; here they
            // keep the order in which they are found.
            let mut colliding_stems: Vec<&'static Grob> = Vec::new();
            for collision in collisions {
                if !collision.is_live() {
                    continue;
                }

                if has_interface(Some(collision), sym!("beam-interface")) && beam::is_cross_staff(collision)? {
                    continue;
                }

                let mut b = Box::new(collision.extent(common[x], Axis::X)?, Interval::EMPTY);
                b[Axis::Y] = collision.extent(common[y], Axis::Y)?;

                if b[Axis::X].at(RIGHT) < x_pos.at(LEFT) || b[Axis::X].at(LEFT) > x_pos.at(RIGHT) {
                    continue;
                }
                if b[Axis::X].is_empty() || b[Axis::Y].is_empty() {
                    continue;
                }

                b[Axis::X].translate(self.x_span - x_pos.at(LEFT));
                b[Axis::Y].translate(-my_y);
                let width = b[Axis::X].length();
                let width_factor = (width / self.staff_space).sqrt();

                for d in [LEFT, RIGHT] {
                    self.add_collision(b[Axis::X].at(d), b[Axis::Y], width_factor);
                }

                let stem = Grob::unsmob(collision.get_object(sym!("stem"))?);
                if let Some(stem) = stem
                    && has_interface(Some(stem), sym!("stem-interface"))
                    && stem::is_normal_stem(stem)?
                    && !colliding_stems.contains(&stem)
                {
                    colliding_stems.push(stem);
                }
            }

            for s in colliding_stems {
                let mut ext = robust_relative_extent(s, common[x], Axis::X)?;
                ext.translate(-x_pos.at(LEFT));
                ext.translate(self.x_span);
                let stem_x = ext.center();

                let stem_dir = nonzero(get_grob_direction(s)?, SUBR)?;
                let mut stem_y = Interval::longest();
                *stem_y.at_mut(-stem_dir) = stem::chord_start_y(s)? + s.relative_coordinate(common[y], Axis::Y)? - my_y;

                let mut factor = self.parameters.stem_collision_factor;
                if Grob::unsmob(s.get_object(sym!("beam"))?).is_none() {
                    factor = 1.0;
                }
                self.add_collision(stem_x, stem_y, factor);
            }
            self.x_span += this_beam.spanner_length()?;
        }
        Ok(())
    }

    fn no_visible_stem_positions(&mut self) -> R<()> {
        if self.head_positions.is_empty() {
            self.unquanted_y = Drul::new(0.0, 0.0);
            return Ok(());
        }

        let mut head_positions = Interval::EMPTY;
        let mut multiplicity = Slice::empty();
        for i in 0..self.head_positions.len() {
            head_positions.unite(self.head_positions[i]);
            multiplicity.unite(self.beam_multiplicity[i]);
        }

        let dir = get_grob_direction(self.beam.grob())?;

        if dir == CENTER {
            warn::programming_error("The beam should have a direction by now.", "");
        }

        let y = contract(
            head_positions.linear_combination(dir.sign()) * 0.5,
            self.staff_space,
            dir.sign() * self.beam_translation * f64::from(multiplicity.length() + 1),
        );

        self.unquanted_y = Drul::new(y, y);
        Ok(())
    }

    fn first_normal_index(&self) -> usize {
        if let Some(i) = self.is_normal.iter().position(|normal| *normal) {
            return i;
        }

        self.beam.programming_error("No normal stems, but asking for first normal stem index.");
        0
    }

    fn last_normal_index(&self) -> usize {
        if let Some(i) = self.is_normal.iter().rposition(|normal| *normal) {
            return i;
        }

        // The text is that of `first_normal_index`, as upstream.
        self.beam.programming_error("No normal stems, but asking for first normal stem index.");
        0
    }

    fn least_squares_positions(&mut self) -> R<()> {
        if self.normal_stem_count == 0 {
            return self.no_visible_stem_positions();
        }

        if self.stem_infos.is_empty() {
            return Ok(());
        }

        let fnx = self.first_normal_index();
        let lnx = self.last_normal_index();

        let ideal =
            Drul::new(self.stem_infos[fnx].ideal_y + self.stem_ypositions[fnx], self.stem_infos[lnx].ideal_y + self.stem_ypositions[lnx]);

        let ldy;
        if delta(&ideal) == 0.0 {
            let chord = Drul::new(self.chord_start_y[0], self.chord_start_y[self.chord_start_y.len() - 1]);

            // Simple beams (2 stems) on the middle line should be allowed
            // to be slightly sloped.  However, if both stems reach the
            // middle line, both ideals are equal.  For that case, an
            // artificial slope is applied.
            if ideal[LEFT] == 0.0 && delta(&chord) != 0.0 && self.stem_infos.len() == 2 {
                let d = direction_of(delta(&chord));
                self.unquanted_y[d] = beam::get_beam_thickness(self.beam.grob())? / 2.0;
                self.unquanted_y[-d] = -self.unquanted_y[d];
            } else {
                self.unquanted_y = ideal;
            }

            ldy = self.unquanted_y[RIGHT] - self.unquanted_y[LEFT];
        } else {
            let mut ideals: Vec<Offset> = Vec::new();
            for i in 0..self.stem_infos.len() {
                if self.is_normal[i] {
                    ideals.push(Offset::new(self.stem_xpositions[i], self.stem_infos[i].ideal_y + self.stem_ypositions[i]));
                }
            }

            let (slope, y) = minimise_least_squares(&ideals);

            let mut dy = slope * self.x_span;

            set_minimum_dy(self.beam.grob(), &mut dy)?;

            ldy = dy;
            self.unquanted_y = Drul::new(y, y + dy);
        }

        self.musical_dy = ldy;
        self.beam.set_property(sym!("least-squares-dy"), Value::real(self.musical_dy))
    }

    /// Determines whether the beam is concave.  The tricky thing is what
    /// to do with beams with chords: there are no real guidelines.
    fn calc_concaveness(&self) -> R<f64> {
        let conc = self.beam.get_property(sym!("concaveness"))?;
        if number::is_number(conc) {
            return scm_to_double(conc);
        }

        if self.is_knee || self.is_xstaff {
            return Ok(0.0);
        }

        let mut beam_dir = CENTER;
        for i in (0..self.is_normal.len()).rev() {
            if self.is_normal[i] && self.stem_infos[i].dir != CENTER {
                beam_dir = self.stem_infos[i].dir;
            }
        }

        if self.normal_stem_count <= 2 {
            return Ok(0.0);
        }

        let mut close_positions: Vec<i32> = Vec::new();
        let mut far_positions: Vec<i32> = Vec::new();
        for i in 0..self.is_normal.len() {
            if self.is_normal[i] {
                // For chords, the note head that is closest to the beam
                // would be the obvious choice; for the beams in the last
                // measure of morgenlied that does not look so good, hence
                // the heads farthest from the beam are tried too.
                let beam_dir = nonzero(beam_dir, "Beam_scoring_problem::calc_concaveness")?;
                close_positions.push(self.head_positions[i].at(beam_dir).round_ties_even() as i32);
                far_positions.push(self.head_positions[i].at(-beam_dir).round_ties_even() as i32);
            }
        }

        Ok(if is_concave_single_notes(if beam_dir == UP { &close_positions } else { &far_positions }, beam_dir) {
            10000.0
        } else {
            (calc_positions_concaveness(&far_positions, beam_dir) + calc_positions_concaveness(&close_positions, beam_dir)) / 2.0
        })
    }

    fn slope_damping(&mut self) -> R<()> {
        if self.normal_stem_count <= 1 {
            return Ok(());
        }

        let s = self.beam.get_property(sym!("damping"))?;
        let mut damping = scm_to_double(s)?;
        let concaveness = self.calc_concaveness()?;
        if (concaveness >= 10000.0) || (damping >= 10000.0) {
            self.unquanted_y[LEFT] = self.unquanted_y[RIGHT];
            self.musical_dy = 0.0;
            damping = 0.0;
        }

        if damping != 0.0 && (damping + concaveness) != 0.0 {
            let dy = self.unquanted_y[RIGHT] - self.unquanted_y[LEFT];

            let mut slope = if dy != 0.0 && self.x_span != 0.0 { dy / self.x_span } else { 0.0 };

            slope = 0.6 * slope.tanh() / (damping + concaveness);

            let mut damped_dy = slope * self.x_span;

            set_minimum_dy(self.beam.grob(), &mut damped_dy)?;

            self.unquanted_y[LEFT] += (dy - damped_dy) / 2.0;
            self.unquanted_y[RIGHT] -= (dy - damped_dy) / 2.0;
        }
        Ok(())
    }

    fn shift_region_to_valid(&mut self) {
        if self.normal_stem_count == 0 {
            return;
        }

        let beam_dy = self.unquanted_y[RIGHT] - self.unquanted_y[LEFT];
        let slope = if self.x_span != 0.0 { beam_dy / self.x_span } else { 0.0 };

        // Shift the positions so that there is a chance of finding good
        // quants (i.e. no short stem failures).
        let mut feasible_left_point = Interval::longest();

        for i in 0..self.stem_infos.len() {
            // TODO upstream: check for invisible here...
            let mut left_y = contract_sub_mul(self.stem_infos[i].shortest_y, slope, self.stem_xpositions[i]);

            // left_y is now relative to the stem; make it relative to the beam.
            left_y += self.stem_ypositions[i];
            let mut flp = Interval::longest();
            // Upstream fails an assertion for a stem without direction.
            let dir = self.stem_infos[i].dir;
            assert!(dir != CENTER, "Beam_scoring_problem::shift_region_to_valid: stem without direction");
            *flp.at_mut(-dir) = left_y;

            feasible_left_point.intersect(flp);
        }

        // These are only updated for objects that are too large for
        // quanting to find a workaround.  Typically, these are notes with
        // stems, and time signatures, key signatures and clefs, which
        // take out the entire area inside the staff as feasible.
        //
        // The thickness and the multiplicity of the beam are disregarded;
        // the beam quanting takes care of computing their impact exactly.
        let min_y_size = 2.0;

        // Intervals into which beams may not fall.
        let mut forbidden_intervals: Vec<Interval> = Vec::new();

        for collision in &self.collisions {
            if collision.x < 0.0 || collision.x > self.x_span {
                continue;
            }

            if collision.y.length() < min_y_size {
                continue;
            }

            let dy = slope * collision.x;

            let mut disallowed = Interval::EMPTY;
            for yd in [DOWN, UP] {
                let left_y = collision.y.at(yd) - dy;
                *disallowed.at_mut(yd) = left_y;
            }

            forbidden_intervals.push(disallowed);
        }

        // std::sort with Interval::left_less.
        cxx_sort::sort_by_less(&mut forbidden_intervals, |a, b| a.left < b.left);
        let mut beam_left_y = self.unquanted_y[LEFT];
        let mut feasible_beam_placements = Interval::new(beam_left_y, beam_left_y);

        let mut minefield = IntervalMinefield::new(feasible_beam_placements, 0.0);
        for forbidden in &forbidden_intervals {
            minefield.add_forbidden_interval(*forbidden);
        }
        minefield.solve();
        feasible_beam_placements = minefield.feasible_placements();

        // If the beam placement falls out of the feasible region, it is
        // pushed to infinity so that it can never be a candidate below.
        for d in [DOWN, UP] {
            if !feasible_left_point.contains(feasible_beam_placements.at(d)) {
                *feasible_beam_placements.at_mut(d) = d.sign() * f64::INFINITY;
            }
        }

        if (feasible_beam_placements.at(UP) == f64::INFINITY && feasible_beam_placements.at(DOWN) == f64::NEG_INFINITY)
            && !feasible_left_point.is_empty()
        {
            // We are somewhat screwed: there is a collision, but at least
            // there is a way to satisfy the stem length constraints.
            beam_left_y = point_in_interval(feasible_left_point, 2.0);
        } else if !feasible_left_point.is_empty() {
            // Only one of them offers a feasible solution.  Pick that one.
            if (beam_left_y - feasible_beam_placements.at(DOWN)).abs() > (beam_left_y - feasible_beam_placements.at(UP)).abs() {
                beam_left_y = feasible_beam_placements.at(UP);
            } else {
                beam_left_y = feasible_beam_placements.at(DOWN);
            }
        } else {
            // We are completely screwed.
            self.beam.warning("no viable initial configuration found: may not find good beam slope");
        }

        self.unquanted_y = Drul::new(beam_left_y, beam_left_y + beam_dy);
    }

    fn generate_quants(&self, scores: &mut Vec<BeamConfiguration>) {
        let mut region_size = self.parameters.region_size as i32;

        // Knees and collisions are harder; try some more possibilities.
        if self.is_knee {
            region_size += 2;
        }
        if !self.collisions.is_empty() {
            region_size += 2;
        }

        let straddle = 0.0;
        let sit = (self.beam_thickness - self.line_thickness) / 2.0;
        let inter = 0.5;
        let hang = 1.0 - (self.beam_thickness - self.line_thickness) / 2.0;
        let base_quants = [straddle, sit, inter, hang];

        // For normal-sized beams with more than 4 beams, the outer beam
        // used for generating quants never interferes with staff lines,
        // but prevents the inside-staff beams from being neatly
        // positioned.  A grid shift compensates for that.
        let mut grid_shift = 0.0;
        // The grid shift only makes sense for widened normal-sized beams.
        if !self.is_knee && self.max_beam_count > 4 && self.length_fraction == 1.0 {
            grid_shift = f64::from(self.max_beam_count - 4) * (1.0 - self.beam_translation);
        }

        // Asymmetry?  Should this run to <= region_size?
        let mut unshifted_quants: Vec<f64> = Vec::new();
        for i in -region_size..region_size {
            for base_quant in base_quants {
                unshifted_quants.push(f64::from(i) + base_quant);
            }
        }

        for i in 0..unshifted_quants.len() {
            for j in 0..unshifted_quants.len() {
                let mut corr = Drul::new(0.0, 0.0);
                if grid_shift != 0.0 {
                    for d in [LEFT, RIGHT] {
                        // Apply the grid shift if the quant is outside a
                        // 5-line staff.  (Quirk: upstream uses quant `i`
                        // for both ends.)
                        if (self.unquanted_y[d] + unshifted_quants[i]) * self.edge_dirs[d].sign() > 2.5 {
                            corr[d] = grid_shift * self.edge_dirs[d].sign();
                        }
                    }
                }
                let c = BeamConfiguration::new_config(
                    self.unquanted_y,
                    Drul::new(unshifted_quants[i] - corr[LEFT], unshifted_quants[j] - corr[RIGHT]),
                );

                if [LEFT, RIGHT].into_iter().all(|d| self.quant_range[d].contains(c.y[d])) {
                    scores.push(c);
                }
            }
        }
    }

    fn one_scorer(&self, config: &mut BeamConfiguration) {
        match config.next_scorer_todo {
            SLOPE_IDEAL => self.score_slope_ideal(config),
            SLOPE_DIRECTION => self.score_slope_direction(config),
            SLOPE_MUSICAL => self.score_slope_musical(config),
            FORBIDDEN => self.score_forbidden_quants(config),
            STEM_LENGTHS => self.score_stem_lengths(config),
            COLLISIONS => self.score_collisions(config),
            HORIZONTAL_INTER => self.score_horizontal_inter_quants(config),
            _ => panic!("Beam_scoring_problem::one_scorer: no such scorer"),
        }
        config.next_scorer_todo += 1;
    }

    fn force_score(&self, inspect_quants: Value, configs: &mut [BeamConfiguration]) -> R<usize> {
        let ins = Drul::new(scm_to_double(inspect_quants.car()?)?, scm_to_double(inspect_quants.cdr()?)?);
        let mut mindist = 1e6;
        let mut best = None;
        for (i, config) in configs.iter().enumerate() {
            let d = (config.y[LEFT] - ins[LEFT]).abs() + (config.y[RIGHT] - ins[RIGHT]).abs();
            if d < mindist {
                best = Some(i);
                mindist = d;
            }
        }
        if mindist > 1e5 {
            warn::programming_error("cannot find quant", "");
        }

        let Some(best) = best else { return null_dereference("Beam_scoring_problem::force_score", "the best configuration") };
        while !configs[best].done() {
            self.one_scorer(&mut configs[best]);
        }

        Ok(best)
    }

    /// `Beam_scoring_problem::solve`: the positions of the ends of the beam.
    pub fn solve(&self) -> R<Drul<f64>> {
        let mut configs: Vec<BeamConfiguration> = Vec::new();
        self.generate_quants(&mut configs);

        if configs.is_empty() {
            warn::programming_error("No viable beam quanting found.  Using unquanted y value.", "");
            return Ok(self.unquanted_y);
        }

        if to_bool(self.beam.get_property(sym!("skip-quanting"))?) {
            return Ok(self.unquanted_y);
        }

        let Some(layout) = self.beam.layout() else { return null_dereference("Beam_scoring_problem::solve", "the layout of a grob") };
        let mut debug = layout.lookup_variable(sym!("debug-beam-scoring")).is_some_and(to_bool);
        let inspect_quants = self.beam.get_property(sym!("inspect-quants"))?;
        let best = if inspect_quants.is_pair() {
            debug = true;
            self.force_score(inspect_quants, &mut configs)?
        } else {
            self.score_best(&mut configs)
        };

        let mut final_positions = configs[best].y;

        if debug {
            // Debug quanting.
            let completed = configs.iter().filter(|config| config.done()).count();

            let card = format!("{} c{}/{}", configs[best].score_card, completed, configs.len());
            self.beam.set_property(sym!("annotation"), Value::string(card))?;
        }

        if self.align_broken_intos {
            let normalized_endpoints = self.beam.get_property_interval(sym!("normalized-endpoints"), Interval::new(0.0, 1.0))?;
            let y_length = final_positions[RIGHT] - final_positions[LEFT];

            final_positions[LEFT] = contract(normalized_endpoints.at(LEFT), y_length, final_positions[LEFT]);
            final_positions[RIGHT] = contract_sub_mul(final_positions[RIGHT], 1.0 - normalized_endpoints.at(RIGHT), y_length);
        }

        Ok(final_positions)
    }

    /// The loop of `solve` that scores configurations until the one with
    /// the fewest demerits is complete; returns its index.
    fn score_best(&self, configs: &mut [BeamConfiguration]) -> usize {
        let mut queue = ConfigQueue { heap: Vec::with_capacity(configs.len()) };
        for i in 0..configs.len() {
            queue.push(configs, i);
        }

        // TODO upstream: it would be neat to generate new configurations
        // on the fly, depending on the best complete score so far; that
        // would do away with the region size altogether.
        loop {
            let best = queue.top();
            if configs[best].done() {
                return best;
            }

            queue.pop(configs);
            self.one_scorer(&mut configs[best]);
            queue.push(configs, best);
        }
    }

    fn score_stem_lengths(&self, config: &mut BeamConfiguration) {
        let limit_penalty = self.parameters.stem_length_limit_penalty;
        let mut score = Drul::new(0.0, 0.0);
        let mut count = Drul::new(0i32, 0i32);

        for i in 0..self.stem_xpositions.len() {
            if !self.is_normal[i] {
                continue;
            }

            let x = self.stem_xpositions[i];
            let dx = self.x_span;
            let beam_y = if dx != 0.0 {
                config.y[RIGHT] * x / dx + config.y[LEFT] * (self.x_span - x) / dx
            } else {
                (config.y[RIGHT] + config.y[LEFT]) / 2.0
            };
            let current_y = beam_y + self.base_lengths[i];
            let length_pen = self.parameters.stem_length_demerit_factor;

            let info = self.stem_infos[i];
            let d = info.dir;

            score[d] = contract(limit_penalty, std_max(0.0, d.sign() * (info.shortest_y - current_y)), score[d]);

            let ideal_diff = d.sign() * (current_y - info.ideal_y);
            let mut ideal_score = shrink_extra_weight(ideal_diff, 1.5);

            // A power makes the scoring strictly convex.  Otherwise a
            // symmetric knee beam (up/down/up/down) does not have an
            // optimum in the middle.
            if self.is_knee {
                ideal_score = ideal_score.powf(1.1);
            }

            score[d] = contract(length_pen, ideal_score, score[d]);
            count[d] += 1;
        }

        // Divide by the number of stems, to make the measure scale-free.
        for d in [DOWN, UP] {
            score[d] /= f64::from(std::cmp::max(count[d], 1));
        }

        // Sometimes, two perfectly symmetric kneed beams have the same
        // score and can be quanted either up or down.  The quanting in
        // the direction of the slope is chosen, so that the first stem
        // always seems longer, reaching to the second, rather than squashed.
        if self.is_knee && (count[LEFT] == count[RIGHT]) && (count[LEFT] == 1) {
            let d = direction_of(delta(&self.unquanted_y));
            if d != CENTER {
                score[d] += if score[d] < 1.0 { 0.01 } else { 0.0 };
            }
        }

        config.add(score[LEFT] + score[RIGHT], "L");
    }

    fn score_slope_direction(&self, config: &mut BeamConfiguration) {
        let dy = delta(&config.y);
        let damped_dy = delta(&self.unquanted_y);
        let mut dem = 0.0;
        // The damping direction penalty is a very harsh measure, while for
        // complex beaming patterns, horizontal is often a good choice.
        if sign(damped_dy) != sign(dy) {
            if dy == 0.0 {
                if (damped_dy / self.x_span).abs() > self.parameters.round_to_zero_slope {
                    dem += self.parameters.damping_direction_penalty;
                } else {
                    dem += self.parameters.hint_direction_penalty;
                }
            } else {
                dem += self.parameters.damping_direction_penalty;
            }
        }

        config.add(dem, "Sd");
    }

    /// The score for going against the direction of the musical pattern.
    fn score_slope_musical(&self, config: &mut BeamConfiguration) {
        let dy = delta(&config.y);
        let dem = self.parameters.musical_direction_factor * std_max(0.0, dy.abs() - self.musical_dy.abs());
        config.add(dem, "Sm");
    }

    /// The score for the deviation from the calculated ideal slope.
    fn score_slope_ideal(&self, config: &mut BeamConfiguration) {
        let dy = delta(&config.y);
        let damped_dy = delta(&self.unquanted_y);
        let mut dem = 0.0;

        let mut slope_penalty = self.parameters.ideal_slope_factor;

        // Cross-staff beams tend to use extreme slopes to get short stems;
        // that is penalised here.
        if self.is_xstaff {
            slope_penalty *= 10.0;
        }

        // Huh, why would a too steep beam be better than a too flat one?
        dem = contract(shrink_extra_weight(damped_dy.abs() - dy.abs(), 1.5), slope_penalty, dem);

        config.add(dem, "Si");
    }

    /// There is some overlap with the forbidden quants, but for horizontal
    /// beams it is much more serious to have staff lines appearing in the
    /// wrong place, hence a separate scorer.
    fn score_horizontal_inter_quants(&self, config: &mut BeamConfiguration) {
        if delta(&config.y) == 0.0 && config.y[LEFT].abs() < self.staff_radius * self.staff_space {
            let yshift = contract_sub_mul(config.y[LEFT], 0.5, self.staff_space);
            if (round_halfway_up(yshift) - yshift).abs() < 0.01 * self.staff_space {
                config.add(self.parameters.horizontal_inter_quant_penalty, "H");
            }
        }
    }

    /// TODO upstream: the fixed secondary beam demerit is probably flawed:
    /// for 32nd and 64th beams the forbidden quants are relatively more
    /// important than stem lengths.
    fn score_forbidden_quants(&self, config: &mut BeamConfiguration) {
        let dy = delta(&config.y);

        let extra_demerit =
            self.parameters.secondary_beam_demerit / f64::from(std::cmp::max(self.edge_beam_counts[LEFT], self.edge_beam_counts[RIGHT]));

        let mut dem = 0.0;
        let eps = self.parameters.beam_eps;

        for d in [LEFT, RIGHT] {
            for j in 1..=self.edge_beam_counts[d] {
                let stem_dir = self.edge_dirs[d];

                // The fudge factor provides a little leniency for
                // borderline cases.  With 2.0, the upper outer line would
                // be in the gap of the (2, sit) quant, leading to a false
                // demerit; 2.2 fixes this case.
                let fudge_factor = 2.2;
                let gap1 = contract_sub_mul(
                    config.y[d],
                    stem_dir.sign(),
                    contract(f64::from(j - 1), self.beam_translation, self.beam_thickness / 2.0) - self.line_thickness / fudge_factor,
                );
                let gap2 = contract_sub_mul(
                    config.y[d],
                    stem_dir.sign(),
                    contract_mul_sub(f64::from(j), self.beam_translation, self.beam_thickness / 2.0) + self.line_thickness / fudge_factor,
                );

                let mut gap = Interval::EMPTY;
                gap.add_point(gap1);
                gap.add_point(gap2);

                let mut k = -self.staff_radius;
                while k <= self.staff_radius + eps {
                    if gap.contains(k) {
                        let dist = std_min((gap.at(UP) - k).abs(), (gap.at(DOWN) - k).abs());

                        // This parameter is tuned to grace-stem-length.ly
                        // (retuned from 0.40 to 0.39 because of slight
                        // increases in the gap length resulting from
                        // measuring beams at their real ends instead of
                        // from the middle of stems).
                        let fixed_demerit = 0.39;

                        dem = contract(extra_demerit, contract((1.0 - fixed_demerit) * (dist / gap.length()), 2.0, fixed_demerit), dem);
                    }
                    k += 1.0;
                }
            }
        }

        config.add(dem, "Fl");
        dem = 0.0;
        if std::cmp::max(self.edge_beam_counts[LEFT], self.edge_beam_counts[RIGHT]) >= 2 {
            let straddle = 0.0;
            let sit = (self.beam_thickness - self.line_thickness) / 2.0;
            let inter = 0.5;
            let hang = 1.0 - (self.beam_thickness - self.line_thickness) / 2.0;
            let my_modf = |x: f64| x - x.floor();

            for d in [LEFT, RIGHT] {
                if self.edge_beam_counts[d] >= 2
                    && contract_sub_mul(config.y[d], self.edge_dirs[d].sign(), self.beam_translation).abs() < self.staff_radius + inter
                {
                    // TODO upstream: up/down symmetry.
                    if self.edge_dirs[d] == UP && dy <= eps && (my_modf(config.y[d]) - sit).abs() < eps {
                        dem += extra_demerit;
                    }

                    if self.edge_dirs[d] == DOWN && dy >= eps && (my_modf(config.y[d]) - hang).abs() < eps {
                        dem += extra_demerit;
                    }
                }

                if self.edge_beam_counts[d] >= 3
                    && contract_sub_mul(config.y[d], 2.0 * self.edge_dirs[d].sign(), self.beam_translation).abs()
                        < self.staff_radius + inter
                {
                    // TODO upstream: up/down symmetry.
                    if self.edge_dirs[d] == UP && dy <= eps && (my_modf(config.y[d]) - straddle).abs() < eps {
                        dem += extra_demerit;
                    }

                    if self.edge_dirs[d] == DOWN && dy >= eps && (my_modf(config.y[d]) - straddle).abs() < eps {
                        dem += extra_demerit;
                    }
                }
            }
        }

        config.add(dem, "Fs");
    }

    fn score_collisions(&self, config: &mut BeamConfiguration) {
        let mut demerits = 0.0;
        for collision in &self.collisions {
            let collision_y = collision.y;
            let x = collision.x;

            let center_beam_y = self.y_at(x, config);
            let mut beam_y = collision.beam_y;
            beam_y.translate(center_beam_y);

            let mut overlap = beam_y;
            overlap.intersect(collision_y);
            let dist =
                if !overlap.is_empty() { 0.0 } else { std_min(beam_y.distance(collision_y.at(DOWN)), beam_y.distance(collision_y.at(UP))) };

            let scale_free = std_max(self.parameters.collision_padding - dist, 0.0) / self.parameters.collision_padding;
            let collision_demerit = collision.base_penalty * scale_free.powf(3.0) * self.parameters.collision_penalty;

            if collision_demerit > 0.0 {
                demerits += collision_demerit;
            }
        }

        config.add(demerits, "C");
    }
}

#[cfg(test)]
mod tests {
    //! Replays the scenarios of `tests/cxx/beam-quanting/harness.cc`,
    //! which records what upstream's `Beam_scoring_problem` computes (see
    //! `run.sh` there); any change here must be mirrored there.

    use std::fmt::Write;

    use lilytub_scheme::intern;

    use super::*;
    use crate::spring::harness::{Rng, num};

    /// The numbers of a line of the expected output: bit patterns, or `nan`.
    fn parse_numbers(fields: &[&str]) -> Vec<f64> {
        fields
            .iter()
            .map(|field| if *field == "nan" { f64::NAN } else { f64::from_bits(u64::from_str_radix(field, 16).expect("bits")) })
            .collect()
    }

    /// Runs the scenario; returns its `slope`, `shift` and `solve` lines.
    ///
    /// The calculation of the slope needs `Staff_symbol_referencer`.  As
    /// long as that is not ported, the slope line is not computed; the
    /// calculation continues with the values of `recorded_slope`.
    fn scenario(seed: i32, recorded_slope: &[f64]) -> R<[Option<String>; 3]> {
        let mut r = Rng::new(seed);

        let layout = OutputDef::new();
        layout.set_variable(intern("line-thickness"), Value::real(0.1));
        layout.set_variable(intern("debug-beam-scoring"), Value::TRUE);
        let meta = Value::list(&[
            Value::cons(intern("name"), intern("Beam")),
            Value::cons(intern("classes"), Value::list(&[intern("Spanner")])),
            Value::cons(intern("interfaces"), Value::list(&[intern("grob-interface")])),
        ]);
        let beam = Spanner::new(Value::list(&[Value::cons(intern("meta"), meta)]))?;
        beam.set_layout(Some(layout));

        // The beam.
        let length_fraction = if r.below(4) == 0 { 0.8 } else { 1.0 };
        const THICKNESSES: [f64; 4] = [0.48, 0.48, 0.384, 0.3];
        let prop_thickness = THICKNESSES[r.below(4) as usize];
        beam.set_property(sym!("beam-thickness"), Value::real(prop_thickness))?;
        let staff_space = if r.below(4) == 0 { 0.875 } else { 1.0 };
        let beam_thickness = prop_thickness / staff_space;
        let line_thickness = 0.1 / staff_space;
        let count_a = r.below(6);
        let count_b = r.below(6);
        let max_beam_count = 1 + (if count_a < count_b { count_a } else { count_b }) as i32;
        let translation = if max_beam_count < 4 {
            (contract(2.0 * 1.0, length_fraction, 0.1 * length_fraction) - prop_thickness) / 2.0
        } else {
            (contract(3.0 * 1.0, length_fraction, 0.1 * length_fraction) - prop_thickness) / 3.0
        };
        let beam_translation = translation / staff_space;

        // The defaults of `BeamQuantParameters::fill`.
        let parameters = BeamQuantParameters {
            beam_eps: 1e-3,
            region_size: 2.0,
            secondary_beam_demerit: 10.0 * (-8.0 * (1.0 - length_fraction).abs()).exp(),
            stem_length_demerit_factor: 5.0,
            horizontal_inter_quant_penalty: 500.0,
            stem_length_limit_penalty: 5000.0,
            damping_direction_penalty: 800.0,
            hint_direction_penalty: 20.0,
            musical_direction_factor: 400.0,
            ideal_slope_factor: 10.0,
            round_to_zero_slope: 0.02,
            collision_penalty: 500.0,
            collision_padding: 0.5 * (length_fraction * length_fraction),
            stem_collision_factor: 0.1,
        };

        let mut p = BeamScoringProblem {
            beam,
            unquanted_y: Drul::new(f64::INFINITY, f64::NEG_INFINITY),
            align_broken_intos: false,
            do_initial_slope_calculations: true,
            staff_space,
            beam_thickness,
            line_thickness,
            musical_dy: 0.0,
            normal_stem_count: 0,
            x_span: 0.0,
            stem_infos: Vec::new(),
            chord_start_y: Vec::new(),
            head_positions: Vec::new(),
            beam_multiplicity: Vec::new(),
            is_normal: Vec::new(),
            base_lengths: Vec::new(),
            stem_xpositions: Vec::new(),
            stem_ypositions: Vec::new(),
            is_xstaff: false,
            is_knee: false,
            parameters,
            staff_radius: 0.0,
            edge_beam_counts: Drul::new(0, 0),
            edge_dirs: Drul::new(CENTER, CENTER),
            quant_range: Drul::new(Interval::EMPTY, Interval::EMPTY),
            max_beam_count,
            length_fraction,
            beam_translation,
            collisions: Vec::new(),
            segments: Vec::new(),
        };

        // The stems.
        let n = 1 + r.below(8);
        let knee = r.below(6) == 0;
        let main_dir = if r.below(2) != 0 { UP } else { DOWN };
        beam.set_property(sym!("direction"), main_dir.to_value())?;
        let mut x = f64::from(r.below(200)) / 100.0;
        let mut pos = r.below(13) as i32 - 6;
        let cross = r.below(10) == 0;
        let mut dirs_found = Drul::new(false, false);
        for _ in 0..n {
            let mut d = main_dir;
            if knee && r.below(2) == 0 {
                d = -main_dir;
            }
            pos += r.below(7) as i32 - 3;
            let mut span = 0;
            if r.below(4) == 0 {
                span = 2 * (1 + r.below(2) as i32);
            }
            let heads = Interval::new(f64::from(pos), f64::from(pos + span));
            let normal = r.below(10) != 0;
            let head_y = heads.at(d) * 0.5;
            let ideal_length = 3.0 + f64::from(r.below(100)) / 100.0;
            let shortest_length = 2.0 + f64::from(r.below(50)) / 100.0;
            p.stem_infos.push(StemInfo {
                dir: d,
                ideal_y: head_y + d.sign() * ideal_length,
                shortest_y: head_y + d.sign() * shortest_length,
            });
            p.chord_start_y.push(heads.at(-d) * 0.5);
            p.head_positions.push(heads);
            p.beam_multiplicity.push(Slice::new(0, r.below(3) as i32));
            p.is_normal.push(normal);
            let mut ypos = 0.0;
            if cross && r.below(2) == 0 {
                ypos = f64::from(r.below(17) as i32 - 8) * 0.5;
            }
            p.stem_ypositions.push(ypos);
            p.base_lengths.push(-ypos);
            p.stem_xpositions.push(x);
            dirs_found[d] = true;
            if normal {
                p.normal_stem_count += 1;
            }
            x += 1.0 + f64::from(r.below(300)) / 100.0;
        }
        if n > 1 {
            p.x_span = p.stem_xpositions[p.stem_xpositions.len() - 1] + f64::from(r.below(3)) * 0.5;
        } else {
            p.x_span = f64::from(r.below(2)) * 1.5;
        }

        p.is_knee = dirs_found[DOWN] && dirs_found[UP];
        p.is_xstaff = cross;
        const RADII: [f64; 4] = [2.0, 2.0, 2.0, 1.0];
        p.staff_radius = RADII[r.below(4) as usize];
        let count_left = 1 + r.below(max_beam_count as u32) as i32;
        let count_right = 1 + r.below(max_beam_count as u32) as i32;
        p.edge_beam_counts = Drul::new(count_left, count_right);
        if p.normal_stem_count != 0 {
            p.edge_dirs = Drul::new(p.stem_infos[0].dir, p.stem_infos[p.stem_infos.len() - 1].dir);
        }

        // As in `init_instance_variables`.
        for d in [LEFT, RIGHT] {
            p.quant_range[d] = Interval::longest();
            let edge =
                if d == LEFT { p.is_normal.iter().position(|normal| *normal) } else { p.is_normal.iter().rposition(|normal| *normal) };
            let Some(edge) = edge else { continue };

            let stem_offset = p.stem_ypositions[edge];
            let mut heads = p.head_positions[edge] * 0.5 * p.staff_space;

            let ed = p.edge_dirs[d];
            heads.widen(contract(
                p.beam_thickness,
                0.5,
                contract(0.5, p.staff_space, f64::from(p.edge_beam_counts[d] - 1) * p.beam_translation),
            ));
            *p.quant_range[d].at_mut(-ed) = heads.at(ed) + stem_offset;
        }

        // The collisions.
        let mut ncoll = 0;
        if r.below(5) >= 3 {
            ncoll = 1 + r.below(4);
        }
        for _ in 0..ncoll {
            let x = contract(f64::from(r.below(1000)) / 1000.0, p.x_span + 1.0, -0.5);
            let y0 = f64::from(r.below(160) as i32 - 80) / 10.0;
            let h = 0.5 + f64::from(r.below(40)) / 10.0;
            let mut y = Interval::new(y0, y0 + h);
            let kind = r.below(6);
            if kind == 0 {
                *y.at_mut(UP) = f64::INFINITY;
            } else if kind == 1 {
                *y.at_mut(DOWN) = f64::NEG_INFINITY;
            }
            let base_penalty = 0.1 + f64::from(r.below(20)) / 10.0;
            let mut beam_y = Interval::EMPTY;
            let beams_there = r.below(4);
            for k in 0..beams_there {
                beam_y.add_point(f64::from(k) * p.beam_translation * if main_dir == UP { -1.0 } else { 1.0 });
            }
            beam_y.widen(0.5 * p.beam_thickness);
            p.collisions.push(BeamCollision { x, y, base_penalty, beam_y });
        }

        // The properties.
        const DAMPINGS: [f64; 8] = [1.25, 1.25, 1.25, 1.25, 0.0, 10000.0, 2.5, 1.25];
        beam.set_property(sym!("damping"), Value::real(DAMPINGS[r.below(8) as usize]))?;
        match r.below(8) {
            0 => beam.set_property(sym!("concaveness"), Value::real(0.0))?,
            1 => beam.set_property(sym!("concaveness"), Value::real(0.3))?,
            2 => beam.set_property(sym!("concaveness"), Value::real(10000.0))?,
            _ => {}
        }

        let slope_ported =
            staff_symbol_referencer::staff_space(beam.grob()).is_ok() && staff_symbol_referencer::line_thickness(beam.grob()).is_ok();
        let slope_line = if slope_ported {
            p.least_squares_positions()?;
            p.slope_damping()?;
            let mut line = format!("{seed} slope");
            num(&mut line, p.unquanted_y[LEFT]);
            num(&mut line, p.unquanted_y[RIGHT]);
            num(&mut line, p.musical_dy);
            Some(line)
        } else {
            p.unquanted_y = Drul::new(recorded_slope[0], recorded_slope[1]);
            p.musical_dy = recorded_slope[2];
            None
        };

        p.shift_region_to_valid();
        let mut shift_line = format!("{seed} shift");
        num(&mut shift_line, p.unquanted_y[LEFT]);
        num(&mut shift_line, p.unquanted_y[RIGHT]);

        if r.below(20) == 0 {
            beam.set_property(sym!("skip-quanting"), Value::TRUE)?;
        }
        if r.below(12) == 0 {
            let inspect_left = f64::from(p.unquanted_y[LEFT] as i32) + f64::from(r.below(9) as i32 - 4) * 0.25;
            let inspect_right = f64::from(p.unquanted_y[RIGHT] as i32) + f64::from(r.below(9) as i32 - 4) * 0.25;
            beam.set_property(sym!("inspect-quants"), Value::cons(Value::real(inspect_left), Value::real(inspect_right)))?;
        }
        if r.below(10) == 0 {
            p.align_broken_intos = true;
            let endpoint_left = f64::from(r.below(5)) / 10.0;
            let endpoint_right = 0.5 + f64::from(r.below(6)) / 10.0;
            beam.set_property(sym!("normalized-endpoints"), Value::cons(Value::real(endpoint_left), Value::real(endpoint_right)))?;
        }

        let result = p.solve()?;
        let mut solve_line = format!("{seed} solve");
        num(&mut solve_line, result[LEFT]);
        num(&mut solve_line, result[RIGHT]);
        let annotation = beam.get_property(sym!("annotation"))?;
        let _ = write!(solve_line, " {}", annotation.as_string().unwrap_or_else(|| "-".to_owned()));

        Ok([slope_line, Some(shift_line), Some(solve_line)])
    }

    #[test]
    #[cfg_attr(
        not(target_os = "macos"),
        ignore = "recorded with macOS's libm, whose tanh, exp and pow round differently from other platforms'"
    )]
    fn agrees_with_upstream() {
        lilytub_scheme::run(|| {
            let data_dir = crate::boot::data_dir().expect("data directory");
            if crate::boot::init_engine(&data_dir).is_err() {
                panic!("{}", lilytub_scheme::report_error());
            }
            // The scenarios provoke many warnings; keep them out of the test output.
            crate::warn::set_loglevel(crate::warn::LOGLEVEL_NONE);

            let expected: Vec<&str> = include_str!("../../tests/cxx/beam-quanting.expected").lines().collect();
            assert_eq!(expected.len(), 3 * 2500);
            let mut failures = Vec::new();
            for lines in expected.chunks(3) {
                let fields: Vec<&str> = lines[0].split(' ').collect();
                let seed: i32 = fields[0].parse().expect("seed");
                let recorded_slope = parse_numbers(&fields[2..]);
                let actual = match scenario(seed, &recorded_slope) {
                    Ok(actual) => actual,
                    Err(_) => panic!("scenario {seed}: {}", lilytub_scheme::report_error()),
                };
                for (expected_line, actual_line) in lines.iter().zip(actual) {
                    if let Some(actual_line) = actual_line
                        && actual_line != *expected_line
                    {
                        failures.push(format!("expected: {expected_line}\n  actual: {actual_line}"));
                    }
                }
            }
            assert!(failures.is_empty(), "{} lines differ; the first:\n{}", failures.len(), failures[0]);
        });
    }

    #[test]
    fn concaveness() {
        // The middle note is closer to an upward beam than both ends.
        assert!(is_concave_single_notes(&[0, 2, 0], UP));
        assert!(!is_concave_single_notes(&[0, -2, 0], UP));
        assert!(is_concave_single_notes(&[0, -2, 0], DOWN));
        // Notes above and below the range of the outer notes.
        assert!(is_concave_single_notes(&[0, 5, -3, 2], UP));
        // A straight line is not concave.
        assert!(!is_concave_single_notes(&[0, 1, 2, 3], UP));
        assert_eq!(calc_positions_concaveness(&[0, 1, 2, 3], UP), 0.0);
        assert_eq!(calc_positions_concaveness(&[0, 3, 3, 3], UP), 0.25);
        assert_eq!(calc_positions_concaveness(&[0, 2, 0], UP), 2.0 / 3.0);
    }

    #[test]
    fn configurations() {
        // The start is truncated towards zero, not rounded.
        let c = BeamConfiguration::new_config(Drul::new(2.75, -2.75), Drul::new(0.5, -0.25));
        assert_eq!(c.y, Drul::new(2.5, -2.25));
        assert_eq!(c.demerits, 0.00075);
        assert_eq!(c.next_scorer_todo, 1);
        assert!(!c.done());
        let mut c = c;
        c.add(0.0, "X");
        c.add(1.005, "L");
        c.add(f64::INFINITY, "C");
        assert_eq!(c.score_card, " L 1.00 C inf");
        assert_eq!(round_halfway_up(-7.5), -7.0);
        assert_eq!(round_halfway_up(7.5), 8.0);
        assert_eq!(shrink_extra_weight(-2.0, 1.5), 3.0);
        assert_eq!(shrink_extra_weight(2.0, 1.5), 2.0);
    }
}
