//! A candidate shape of a slur and its scoring (lily/slur-configuration.cc,
//! lily/include/slur-configuration.hh).

use lilypot_scheme::{R, sym};

use crate::bezier::get_slur_indent_height;
use crate::geometry::dot_product;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::{SlurScoreState, cxx_max, cxx_min, format_2f, null_dereference};
use crate::layout::{staff_symbol_referencer, stem};
use crate::misc::{contract, contract_sub_mul, linear_interpolate, peak_around, round_halfway_up};

/// `avoid_staff_line`: moves the curve away from a staff line that it
/// would run along where it is horizontal.
pub fn avoid_staff_line(state: &SlurScoreState, mut bez: Bezier) -> R<Bezier> {
    let horiz = Offset::new(1.0, 0.0);
    let ts = bez.solve_derivative(horiz);

    // TODO (upstream): handle case of broken slur.
    if let (Some(&t), Some(staff)) = (ts.first(), state.extremes[LEFT].staff)
        && state.extremes[LEFT].staff == state.extremes[RIGHT].staff
    {
        // t is the first (usually only) point where the slur is horizontal.
        let y = bez.curve_point(t)[Axis::Y];
        // A Bezier curve at t moves 3t-3t² as far as the middle control points.
        let factor = 3.0 * t * (1.0 - t);

        let p = 2.0 * (y - staff.relative_coordinate(state.common(Axis::Y), Axis::Y)?) / state.staff_space;

        let mut round_p = round_halfway_up(p) as i32;
        if !staff_symbol_referencer::on_staff_line(staff, round_p)? {
            round_p += if p > f64::from(round_p) { 1 } else { -1 };
        }
        if !staff_symbol_referencer::on_staff_line(staff, round_p)? {
            return Ok(bez);
        }

        let distance = (p - f64::from(round_p)) * state.staff_space / 2.0;
        // Allow half the thickness of the slur at the point t, plus one basic
        // blot-diameter (half for the slur outline, half for the staff line).
        let min_distance = contract(0.5 * state.thickness, factor, state.line_thickness)
            + if state.dir.sign() * distance > 0.0 {
                state.parameters.gap_to_staffline_inside
            } else {
                state.parameters.gap_to_staffline_outside
            };
        if distance.abs() < min_distance {
            let resolution_dir = if distance > 0.0 { UP } else { DOWN };

            let dy = resolution_dir.sign() * (min_distance - distance.abs());

            // Shape the curve, moving the horizontal point by factor * dy.
            bez.control[1][Axis::Y] += dy;
            bez.control[2][Axis::Y] += dy;
            // Move the entire curve by the remaining amount.
            bez.translate(Offset::new(0.0, contract_sub_mul(dy, factor, dy)));
        }
    }
    Ok(bez)
}

/// `fit_factor`: by how much the curve has to grow in height to pass the
/// points to avoid.
pub fn fit_factor(dz_unit: Offset, dz_perp: Offset, close_to_edge_length: f64, mut curve: Bezier, d: Direction, avoid: &[Offset]) -> f64 {
    let mut fit_factor = 0.0;
    let x0 = curve.control[0];
    curve.translate(-x0);
    curve.rotate(-dz_unit.angle_degrees());
    curve.scale(1.0, d.sign());

    let mut curve_xext = Interval::EMPTY;
    curve_xext.add_point(curve.control[0][Axis::X]);
    curve_xext.add_point(curve.control[3][Axis::X]);

    for &point in avoid {
        let z = point - x0;
        let p = Offset::new(dot_product(z, dz_unit), d.sign() * dot_product(z, dz_perp));

        let mut close_to_edge = false;
        for side in [LEFT, RIGHT] {
            close_to_edge = close_to_edge || -side.sign() * (p[Axis::X] - curve_xext.at(side)) < close_to_edge_length;
        }

        if close_to_edge {
            continue;
        }

        let eps = 0.01;
        let mut pext = Interval::new(-1.0, 1.0) * eps + p[Axis::X];
        pext.intersect(curve_xext);

        if pext.is_empty() || pext.length() <= 1.999 * eps {
            continue;
        }

        let y = curve.get_other_coordinate(Axis::X, p[Axis::X]);
        if y != 0.0 {
            fit_factor = cxx_max(fit_factor, p[Axis::Y] / y);
        }
    }
    fit_factor
}

/// The scoring functions, ordered by increasing computational cost
/// (`Slur_configuration::Slur_scorers`).
pub const INITIAL_SCORE: i32 = 0;
pub const SLOPE: i32 = 1;
pub const EDGES: i32 = 2;
pub const EXTRA_ENCOMPASS: i32 = 3;
pub const ENCOMPASS: i32 = 4;
pub const NUM_SCORERS: i32 = 5;

/// `Slur_configuration`: a candidate position for a slur.
#[derive(Clone, Debug)]
pub struct SlurConfiguration {
    score: f64,
    score_card: String,

    pub attachment: Drul<Offset>,
    pub curve: Bezier,
    pub height: f64,
    pub index: usize,

    pub next_scorer_todo: i32,
}

impl Default for SlurConfiguration {
    fn default() -> SlurConfiguration {
        SlurConfiguration::new()
    }
}

impl SlurConfiguration {
    /// `Slur_configuration::Slur_configuration`.  Upstream leaves `height_`
    /// and `next_scorer_todo_` uninitialized.
    pub fn new() -> SlurConfiguration {
        SlurConfiguration {
            score: 0.0,
            score_card: String::new(),
            attachment: Drul::default(),
            curve: Bezier::default(),
            height: 0.0,
            index: usize::MAX,
            next_scorer_todo: INITIAL_SCORE,
        }
    }

    pub fn score(&self) -> f64 {
        self.score
    }

    pub fn card(&self) -> String {
        self.score_card.clone()
    }

    /// `Slur_configuration::generate_curve`.
    pub fn generate_curve(&mut self, state: &SlurScoreState, r_0: f64, h_inf: f64, avoid: &[Offset]) -> R<()> {
        let dz = self.attachment[RIGHT] - self.attachment[LEFT];
        let mut dz_unit = dz;
        dz_unit *= 1.0 / dz.length();
        // A complex multiplication: the unit vector turned by 90 degrees.
        let dz_perp = dz_unit * Offset::new(0.0, 1.0);

        let (mut indent, mut height) = get_slur_indent_height(dz.length(), h_inf, r_0);

        let len = dz.length();

        // This condition,
        //
        //   len^2 > 4h^2 +  3 (i + 1/3len)^2  - 1/3 len^2
        //
        // is equivalent to:
        //
        //   |bez' (0)| < | bez' (.5)|
        //
        // when (control2 - control1) has the same direction as
        // (control3 - control0).

        let max_indent = len / 3.1;
        indent = cxx_min(indent, max_indent);

        let a1 = len * len / 3.0;
        let a2 = 0.75 * ((indent + len / 3.0) * (indent + len / 3.0));
        let mut max_h = a1 - a2;

        if max_h < 0.0 {
            warn::programming_error("slur indent too small", "");
            max_h = len / 3.0;
        } else {
            max_h = max_h.sqrt();
        }

        let eccentricity = state.slur.get_property_real(sym!("eccentricity"), 0.0)?;

        let x1 = eccentricity + indent;
        let x2 = eccentricity - indent;

        let dir = state.dir.sign();
        let shape = |height: f64| Bezier {
            control: [
                self.attachment[LEFT],
                self.attachment[LEFT] + dz_perp * height * dir + dz_unit * x1,
                self.attachment[RIGHT] + dz_perp * height * dir + dz_unit * x2,
                self.attachment[RIGHT],
            ],
        };
        let curve = shape(height);

        let ff = fit_factor(dz_unit, dz_perp, state.parameters.close_to_edge_length, curve, state.dir, avoid);

        height = cxx_max(height, cxx_min(height * ff, max_h));

        let curve = shape(height);

        self.curve = avoid_staff_line(state, curve)?;
        self.height = height;
        Ok(())
    }

    /// `Slur_configuration::add_score`.
    pub fn add_score(&mut self, mut s: f64, desc: &str) {
        if s < 0.0 {
            warn::programming_error("Negative demerits found for slur.  Ignoring", "");
            s = 0.0;
        }

        if s != 0.0 {
            if !self.score_card.is_empty() {
                self.score_card += ", ";
            }
            self.score_card += &format!("{desc}={}", format_2f(s));
            self.score += s;
        }
    }

    /// `Slur_configuration::score_encompass`.
    fn score_encompass(&mut self, state: &SlurScoreState) {
        let bez = self.curve;
        let mut demerit = 0.0;
        let dir = state.dir.sign();

        // Distances for heads that are between slur and line between
        // attachment points.
        let mut convex_head_distances: Vec<f64> = Vec::new();
        for (j, info) in state.encompass_infos.iter().enumerate() {
            let x = info.x;

            let l_edge = j == 0;
            let r_edge = j == state.encompass_infos.len() - 1;
            let edge = l_edge || r_edge;

            if !(x < self.attachment[RIGHT][Axis::X] && x > self.attachment[LEFT][Axis::X]) {
                continue;
            }

            let y = bez.get_other_coordinate(Axis::X, x);
            if !edge {
                let head_dy = y - info.head;
                if dir * head_dy < 0.0 {
                    demerit += state.parameters.head_encompass_penalty;
                    convex_head_distances.push(0.0);
                } else {
                    let mut hd = if head_dy != 0.0 {
                        1.0 / head_dy.abs() - 1.0 / state.parameters.free_head_distance
                    } else {
                        state.parameters.head_encompass_penalty
                    };
                    hd = cxx_min(cxx_max(hd, 0.0), state.parameters.head_encompass_penalty);

                    demerit += hd;
                }

                let line_y = linear_interpolate(
                    x,
                    self.attachment[RIGHT][Axis::X],
                    self.attachment[LEFT][Axis::X],
                    self.attachment[RIGHT][Axis::Y],
                    self.attachment[LEFT][Axis::Y],
                );

                // Upstream's condition here is a constant `1`.
                let closest = dir * cxx_max(dir * info.get_point(state.dir), dir * line_y);
                let d = (closest - y).abs();

                convex_head_distances.push(d);
            }

            if dir * (y - info.stem) < 0.0 {
                let mut stem_dem = state.parameters.stem_encompass_penalty;
                if (l_edge && state.dir == UP) || (r_edge && state.dir == DOWN) {
                    stem_dem /= 5.0;
                }

                demerit += stem_dem;
            }
        }
        self.add_score(demerit, "encompass");

        let mut n = convex_head_distances.len();
        if n != 0 {
            let mut avg_distance = 0.0;
            let mut min_dist = f64::INFINITY;

            for &distance in &convex_head_distances {
                min_dist = cxx_min(min_dist, distance);
                avg_distance += distance;
            }

            // For slurs over 3 or 4 heads, the average distance is not a
            // good normalizer.
            if n <= 2 {
                let fact = 1.0;
                avg_distance += self.height * fact;
                n += 1;
            }

            // TODO (upstream): maybe it's better to use
            // (avgdist - mindist)*factor as penalty.
            avg_distance /= n as f64;
            let mut variance_penalty = state.parameters.head_slur_distance_max_ratio;
            if min_dist > 0.0 {
                variance_penalty = cxx_min(avg_distance / (min_dist + state.parameters.absolute_closeness_measure) - 1.0, variance_penalty);
            }

            variance_penalty = cxx_max(variance_penalty, 0.0);
            variance_penalty *= state.parameters.head_slur_distance_factor;

            self.add_score(variance_penalty, "variance");
        }
    }

    /// `Slur_configuration::score_extra_encompass`.
    fn score_extra_encompass(&mut self, state: &SlurScoreState) -> R<()> {
        // we find forbidden attachments
        let mut forbidden_attachments: Vec<Offset> = Vec::new();
        for info in &state.extra_encompass_infos {
            if crate::grob::has_interface(info.grob, sym!("tie-interface")) {
                let t = info.grob.expect("a grob with an interface");
                let common_x = Grob::get_vertical_axis_group(Some(t));
                let rp = t.relative_coordinate(common_x, Axis::X)?;
                let mut cp = t.get_property(sym!("control-points"))?;

                let mut b = Bezier::default();
                for control in &mut b.control {
                    match cp.as_pair() {
                        Some(pair) => {
                            *control = Offset::from_value(pair.car());
                            cp = pair.cdr();
                        }
                        None => *control = Offset::new(0.0, 0.0),
                    }
                }
                forbidden_attachments.push(b.control[0] + Offset::new(rp, 0.0));
                forbidden_attachments.push(b.control[3] + Offset::new(rp, 0.0));
            }
        }

        let mut too_close = false;
        for &forbidden in &forbidden_attachments {
            for side in [LEFT, RIGHT] {
                if (forbidden - self.attachment[side]).length() < state.parameters.slur_tie_extrema_min_distance {
                    too_close = true;
                    break;
                }
            }
        }

        if too_close {
            self.add_score(state.parameters.slur_tie_extrema_min_distance_penalty, "extra");
        }

        for info in &state.extra_encompass_infos {
            let attachment = self.attachment;

            let slur_wid = Interval::new(attachment[LEFT][Axis::X], attachment[RIGHT][Axis::X]);

            // to prevent numerical inaccuracies in
            // Bezier::get_other_coordinate ().

            let mut found = false;
            let mut y = 0.0;

            for d in [LEFT, RIGHT] {
                // We need to check for the bound explicitly, since the
                // slur-ending can be almost vertical, making the Y
                // coordinate a bad approximation of the object-slur
                // distance.
                let Some(as_item) = info.grob.and_then(Grob::as_item) else { continue };

                let mut item_x = as_item.extent(state.common(Axis::X), Axis::X)?;
                item_x.intersect(state.extremes[d].slur_head_x_extent);
                if !item_x.is_empty() {
                    y = attachment[d][Axis::Y];
                    found = true;
                }
            }

            if !found {
                let x = info.extents[Axis::X].linear_combination(info.idx);

                if !slur_wid.contains(x) {
                    continue;
                }

                y = self.curve.get_other_coordinate(Axis::X, x);
            }

            let mut dist = 0.0;
            if info.type_ == sym!("around") {
                dist = info.extents[Axis::Y].distance(y);
            }
            // Have to score too: the curve enumeration is limited in its
            // shape, and may produce curves which collide anyway.
            else if info.type_ == sym!("inside") {
                dist = state.dir.sign() * (y - info.extents[Axis::Y].at(state.dir));
            } else {
                warn::programming_error("unknown avoidance type", "");
            }

            dist = cxx_max(dist, 0.0);

            let penalty = info.penalty
                * peak_around(0.1 * state.parameters.extra_encompass_free_distance, state.parameters.extra_encompass_free_distance, dist);

            self.add_score(penalty, "extra");
        }
        Ok(())
    }

    /// `Slur_configuration::score_edges`.
    fn score_edges(&mut self, state: &SlurScoreState) -> R<()> {
        let dz = self.attachment[RIGHT] - self.attachment[LEFT];
        let slope = dz[Axis::Y] / dz[Axis::X];
        let factor = state.parameters.edge_attraction_factor;
        for d in [LEFT, RIGHT] {
            let y = self.attachment[d][Axis::Y];
            let dy = (y - state.base_attachments[d][Axis::Y]).abs();
            let mut demerit = factor * dy;
            if let Some(stem) = state.extremes[d].stem
                && state.extremes[d].stem_dir == state.dir
                // TODO (upstream) - Stem::get_beaming() should be precomputed.
                && stem::get_beaming(stem.grob(), -d)? == 0
            {
                demerit /= 5.0;
            }

            demerit *= (f64::from(state.dir.0 * d.0) * slope * state.parameters.edge_slope_exponent).exp();

            let dir_str = if d == LEFT { "L" } else { "R" };
            self.add_score(demerit, &format!("{dir_str} edge"));
        }
        Ok(())
    }

    /// `Slur_configuration::score_slopes`.
    fn score_slopes(&mut self, state: &SlurScoreState) {
        let dy = state.musical_dy;
        let slur_dz = self.attachment[RIGHT] - self.attachment[LEFT];
        let slur_dy = slur_dz[Axis::Y];
        let mut demerit = 0.0;

        demerit = contract(
            cxx_max((slur_dy / slur_dz[Axis::X]).abs() - state.parameters.max_slope, 0.0),
            state.parameters.max_slope_factor,
            demerit,
        );

        // 0.2: account for staffline offset.
        let mut max_dy = dy.abs() + 0.2;
        if state.edge_has_beams {
            max_dy += 1.0;
        }

        if !state.is_broken {
            demerit = contract(state.parameters.steeper_slope_factor, cxx_max(slur_dy.abs() - max_dy, 0.0), demerit);
        }

        // Upstream adds the demerit for the maximum slope a second time.
        demerit = contract(
            cxx_max((slur_dy / slur_dz[Axis::X]).abs() - state.parameters.max_slope, 0.0),
            state.parameters.max_slope_factor,
            demerit,
        );

        // This morally checks for 0, but account for rounding errors.  TODO
        // (upstream): use a detail to set a threshold for what a
        // 'horizontal' slur is?
        if dy.abs() < 0.01 && slur_dy.abs() > 0.01 && !state.is_broken {
            demerit += state.parameters.non_horizontal_penalty;
        }

        if cxx_sign(dy) != 0 && !state.is_broken && cxx_sign(slur_dy) != 0 && cxx_sign(slur_dy) != cxx_sign(dy) {
            demerit += if state.edge_has_beams { state.parameters.same_slope_penalty / 10.0 } else { state.parameters.same_slope_penalty };
        }

        self.add_score(demerit, "slope");
    }

    /// `Slur_configuration::run_next_scorer`.
    pub fn run_next_scorer(&mut self, state: &SlurScoreState) -> R<()> {
        match self.next_scorer_todo {
            EXTRA_ENCOMPASS => self.score_extra_encompass(state)?,
            SLOPE => self.score_slopes(state),
            EDGES => self.score_edges(state)?,
            ENCOMPASS => self.score_encompass(state),
            // Upstream asserts.
            _ => return null_dereference("Slur_configuration::run_next_scorer", "a scorer after the last one"),
        }
        self.next_scorer_todo += 1;
        Ok(())
    }

    pub fn done(&self) -> bool {
        self.next_scorer_todo >= NUM_SCORERS
    }

    /// `Slur_configuration::new_config`.
    pub fn new_config(offs: &Drul<Offset>, idx: usize) -> SlurConfiguration {
        let mut conf = SlurConfiguration::new();
        conf.attachment = *offs;
        conf.index = idx;
        conf.next_scorer_todo = INITIAL_SCORE + 1;
        conf
    }
}

/// `sign` (flower/include/real.hh): the sign bit decides for everything
/// but zero, also for NaN.
fn cxx_sign(x: f64) -> i32 {
    if x != 0.0 { if x.is_sign_negative() { -1 } else { 1 } } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_card() {
        let mut conf = SlurConfiguration::new_config(&Drul::new(Offset::new(0.0, 0.0), Offset::new(4.0, 1.0)), 7);
        assert_eq!(conf.index, 7);
        assert_eq!(conf.next_scorer_todo, SLOPE);
        assert!(!conf.done());
        conf.add_score(0.0, "zero");
        assert_eq!(conf.card(), "");
        conf.add_score(1.005, "slope");
        conf.add_score(2.5, "L edge");
        assert_eq!(conf.card(), "slope=1.00, L edge=2.50");
        assert_eq!(conf.score(), 3.505);
    }

    #[test]
    fn fit_factor_of_points() {
        let curve = Bezier { control: [Offset::new(0.0, 0.0), Offset::new(1.0, 1.0), Offset::new(3.0, 1.0), Offset::new(4.0, 0.0)] };
        let unit = Offset::new(1.0, 0.0);
        let perp = unit * Offset::new(0.0, 1.0);
        assert_eq!(perp, Offset::new(0.0, 1.0));
        // The curve is 0.75 high in the middle; a point 1.5 above the base
        // line there asks for twice the height.
        assert_eq!(fit_factor(unit, perp, 0.5, curve, UP, &[Offset::new(2.0, 1.5)]), 2.0);
        // Points close to the edges and outside of the curve do not count.
        assert_eq!(fit_factor(unit, perp, 0.5, curve, UP, &[Offset::new(0.25, 5.0), Offset::new(3.75, 5.0), Offset::new(9.0, 5.0)]), 0.0);
        // A slur below its notes: points below the base line count.
        let mut down = curve;
        down.scale(1.0, -1.0);
        assert_eq!(fit_factor(unit, perp, 0.5, down, DOWN, &[Offset::new(2.0, -1.5)]), 2.0);
    }
}
