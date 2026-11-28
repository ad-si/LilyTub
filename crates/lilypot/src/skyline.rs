//! Skylines: the outline of a set of objects seen along a horizon axis
//! (lily/skyline.cc, lily/skyline-pair.cc, lily/skyline-scheme.cc).
//!
//! A skyline is a sequence of non-overlapping buildings.  Each building
//! has a start, an end, and a roof that may be sloped.  These invariants
//! hold for a skyline built by this module:
//!
//! - the first building starts at -infinity and the last one ends at
//!   infinity;
//! - a building of infinite length has a flat roof;
//! - each building starts where the previous one ends.
//!
//! A skyline can also point down.  It is then stored upside-down, so that
//! merging does not need to know the direction; only the distance between
//! an UP and a DOWN skyline does.
//!
//! Buildings of zero width are accepted, as upstream does since 2012.
//!
//! Skylines of stencils (`ly:skylines-for-stencil`) are built in
//! `stencil_integral.rs`.

use std::collections::VecDeque;
use std::ops::{Index, IndexMut};

use lilypot_scheme::{Object, R, Value, error, number, prim, sym};

use crate::cxx_sort;
use crate::geometry::{Axis, Box, CENTER, DOWN, Direction, Interval, LEFT, Offset, RIGHT, UP};
use crate::misc::contract;
use crate::scm::{assert_smob, assert_type, to_real, type_error};
use crate::{smob_predicate, warn};

const INFINITY: f64 = f64::INFINITY;

/// `std::max`: unlike `f64::max`, the result is `a` if either is NaN.
fn max(a: f64, b: f64) -> f64 {
    if a < b { b } else { a }
}

/// `std::min`: unlike `f64::min`, the result is `a` if either is NaN.
fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

/// `printf ("%f")`.
fn c_float(x: f64) -> String {
    if x.is_nan() { if x.is_sign_negative() { "-nan".to_owned() } else { "nan".to_owned() } } else { format!("{x:.6}") }
}

/// A line segment given by its two end points, in either order.
pub type Segment = [Offset; 2];

/// One piece of a skyline: a roof `slope * x + y_intercept` over `x`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Building {
    pub x: Interval,
    pub y_intercept: f64,
    pub slope: f64,
}

impl Building {
    pub fn new(start: f64, start_height: f64, end_height: f64, end: f64) -> Building {
        if start.is_infinite() || end.is_infinite() {
            assert!(start_height == end_height, "a building of infinite length must be flat");
        }
        let mut b = Building { x: Interval::new(start, end), y_intercept: 0.0, slope: 0.0 };
        b.precompute(start_height, end_height);
        b
    }

    /// The side of the box `b` that faces `sky`.
    pub fn from_box(b: &Box, horizon_axis: Axis, sky: Direction) -> Building {
        // Upstream's interval indexing asserts that the direction is not the centre.
        assert!(sky != CENTER, "a building needs a direction");
        let height = sky.sign() * b[horizon_axis.other()].at(sky);
        let mut building = Building { x: b[horizon_axis], y_intercept: 0.0, slope: 0.0 };
        building.precompute(height, height);
        building
    }

    fn precompute(&mut self, start_height: f64, end_height: f64) {
        // Two equal infinite heights would give NaN, not 0, from the division.
        self.slope = 0.0;
        if start_height != end_height {
            self.slope = (end_height - start_height) / self.x.length();
        }
        assert!(self.slope.is_finite(), "the slope of a building must be finite");

        if self.x.left.is_infinite() {
            assert!(start_height == end_height, "a building of infinite length must be flat");
            self.y_intercept = start_height;
        } else if self.slope.abs() > 1e6 {
            // Too steep to be stored in slope-intercept form, given round-off error.
            self.slope = 0.0;
            self.y_intercept = max(start_height, end_height);
        } else {
            self.y_intercept = contract(-self.slope, self.x.left, start_height);
        }
    }

    pub fn height(&self, x: f64) -> f64 {
        if x.is_infinite() { self.y_intercept } else { contract(self.slope, x, self.y_intercept) }
    }

    /// The abscissa at which the roofs of the two buildings intersect.
    /// Only meaningful if they do, which is not checked because rounding
    /// could make the check fail for roofs that nearly intersect.
    pub fn intersection_x(&self, other: &Building) -> f64 {
        let slope_delta = other.slope - self.slope;
        // For (nearly) parallel roofs, e.g. when merging two identical
        // buildings, dividing by the small difference would be inaccurate.
        if slope_delta.abs() < 1e-4 {
            return max(self.x.left, other.x.left);
        }
        (self.y_intercept - other.y_intercept) / slope_delta
    }

    /// Whether this roof is strictly higher than the other one at `x`.
    pub fn above(&self, other: &Building, x: f64) -> bool {
        if self.y_intercept.is_infinite() || other.y_intercept.is_infinite() || x.is_infinite() {
            self.y_intercept > other.y_intercept
        } else {
            contract(self.slope - other.slope, x, self.y_intercept) > other.y_intercept
        }
    }

    fn describe(&self) -> String {
        format!("{} x + {} from {} to {}\n", c_float(self.slope), c_float(self.y_intercept), c_float(self.x.left), c_float(self.x.right))
    }

    pub fn print(&self) {
        print!("{}", self.describe());
    }
}

/// Merges two skylines, each a complete sequence of buildings.  If one of
/// them has no buildings at all, `result` is left as it is.
fn internal_merge_skyline(sbp: &[Building], scp: &[Building], result: &mut Vec<Building>) {
    if sbp.is_empty() || scp.is_empty() {
        warn::programming_error("tried to merge an empty skyline", "");
        return;
    }
    result.clear();
    result.reserve(sbp.len().max(scp.len()));
    let (mut sbp, mut scp) = (sbp, scp);
    let (mut bit, mut cit) = (0usize, 0usize);

    let mut b = sbp[bit];
    while cit < scp.len() {
        // Building b continues from the previous pass.  Building c is
        // newly considered, and starts no earlier than b started.  The
        // comments draw b as if its roof had zero slope ----. with dashes
        // where b lies above c.  The roof of c could rise / or fall \
        // through the roof of b, or the vertical sides | of c could
        // intersect the roof of b.
        let mut c = scp[cit];
        if b.x.right < c.x.right {
            // Finish with b.
            if b.x.right <= b.x.left {
                // We are already finished with b.
            } else if c.above(&b, c.x.left) {
                // -|   . |
                let mut m = b;
                m.x.right = c.x.left;
                if m.x.right > m.x.left {
                    result.push(m);
                }
                if b.above(&c, b.x.right) {
                    // -|\--.
                    let mut n = c;
                    b.x.left = b.intersection_x(&c);
                    n.x.right = b.x.left;
                    result.push(n);
                    result.push(b);
                    c.x.left = b.x.right;
                }
            } else {
                if c.above(&b, b.x.right) {
                    // ---/ . |
                    b.x.right = b.intersection_x(&c);
                    c.x.left = b.x.right;
                } else {
                    // -----.
                    c.x.left = b.x.right;
                }
                result.push(b);
            }
            // c continues further, so it becomes b for the next pass.
            b = c;
            std::mem::swap(&mut bit, &mut cit);
            std::mem::swap(&mut sbp, &mut scp);
        } else {
            // b.x.right >= c.x.right, so finish with c.
            if c.above(&b, c.x.left) {
                // -| |---.
                let mut m = b;
                m.x.right = c.x.left;
                if m.x.right > m.x.left {
                    result.push(m);
                }
                if b.above(&c, c.x.right) {
                    // -| \---.
                    c.x.right = b.intersection_x(&c);
                }
            } else if c.above(&b, c.x.right) {
                // ---/|--.
                let mut m = b;
                m.x.right = b.intersection_x(&c);
                c.x.left = m.x.right;
                result.push(m);
            } else {
                // c is completely hidden by b.
                cit += 1;
                continue;
            }
            result.push(c);
            b.x.left = c.x.right;
        }
        cit += 1;
    }
    if b.x.right > b.x.left {
        result.push(b);
    }
}

fn empty_building() -> Building {
    Building::new(-INFINITY, -INFINITY, -INFINITY, INFINITY)
}

/// The buildings of a skyline without any mass.
fn empty_skyline() -> Vec<Building> {
    vec![empty_building()]
}

/// The buildings of a skyline containing only the building `b`.
fn single_skyline(b: Building) -> Vec<Building> {
    assert!(b.x.right >= b.x.left, "a building must not end before it starts");

    let mut ret = Vec::new();
    if b.x.left != -INFINITY {
        ret.push(Building::new(-INFINITY, -INFINITY, -INFINITY, b.x.left));
    }
    ret.push(b);
    if b.x.right != INFINITY {
        ret.push(Building::new(b.x.right, -INFINITY, -INFINITY, INFINITY));
    }
    ret
}

/// Partitions the sorted `buildings` into the rest (first) and a
/// non-overlapping skyline (second).
fn non_overlapping_skyline(buildings: &[Building]) -> (Vec<Building>, Vec<Building>) {
    let mut trimmed = Vec::with_capacity(buildings.len() / 2);
    let mut result = Vec::with_capacity(buildings.len() / 2);
    let mut last_end = -INFINITY;
    let mut last_building = empty_building();
    for b in buildings {
        let x1 = b.x.left;
        let y1 = b.height(b.x.left);
        let x2 = b.x.right;
        let y2 = b.height(b.x.right);

        // Drop buildings that will obviously have no effect.
        if last_building.height(x1) >= y1 && last_building.x.right >= x2 && last_building.height(x2) >= y2 {
            continue;
        }

        if x1 < last_end {
            trimmed.push(*b);
            continue;
        }

        // Empty buildings fill the gaps.
        if x1 > last_end {
            result.push(Building::new(last_end, -INFINITY, -INFINITY, x1));
        }

        result.push(*b);
        last_building = *b;
        last_end = b.x.right;
    }

    if last_end < INFINITY {
        result.push(Building::new(last_end, -INFINITY, -INFINITY, INFINITY));
    }
    (trimmed, result)
}

/// Upstream's `LessThanBuilding`: by start, the higher building first.
fn less_than_building(b1: &Building, b2: &Building) -> bool {
    b1.x.left < b2.x.left || (b1.x.left == b2.x.left && b1.height(b1.x.left) > b2.height(b1.x.left))
}

/// Turns buildings that may overlap, in any order, into an ordered
/// sequence of non-overlapping buildings.
fn internal_build_skyline(mut buildings: Vec<Building>) -> Vec<Building> {
    match buildings.len() {
        0 => return empty_skyline(),
        1 => return single_skyline(buildings[0]),
        _ => {}
    }

    // The order of buildings that compare equal (same start, same height
    // there) is libc++'s.
    cxx_sort::sort_by_less(&mut buildings, less_than_building);

    let mut partials: VecDeque<Vec<Building>> = VecDeque::new();
    while !buildings.is_empty() {
        let (trimmed, partial) = non_overlapping_skyline(&buildings);
        partials.push_back(partial);
        buildings = trimmed;
    }

    while let Some(one) = partials.pop_front() {
        let Some(two) = partials.pop_front() else { return one };
        let mut merged = Vec::new();
        internal_merge_skyline(&one, &two, &mut merged);
        partials.push_back(merged);
    }
    unreachable!("buildings always yield a partial skyline")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skyline {
    buildings: Vec<Building>,
    sky: Direction,
}

/// Upstream's argumentless constructor: an empty skyline pointing up.
impl Default for Skyline {
    fn default() -> Skyline {
        Skyline::new(UP)
    }
}

impl Skyline {
    /// An empty skyline.
    pub fn new(sky: Direction) -> Skyline {
        Skyline { buildings: empty_skyline(), sky }
    }

    /// Builds a skyline from boxes.  Boxes that are empty on either axis
    /// are ignored.
    pub fn from_boxes(boxes: &[Box], horizon_axis: Axis, sky: Direction) -> Skyline {
        let mut buildings = Vec::with_capacity(boxes.len());
        for b in boxes {
            if !b.is_empty_on(Axis::X) && !b.is_empty_on(Axis::Y) {
                buildings.push(Building::from_box(b, horizon_axis, sky));
            }
        }
        Skyline { buildings: internal_build_skyline(buildings), sky }
    }

    /// Builds a skyline from line segments, which may run from left to
    /// right or from right to left.
    pub fn from_segments(segments: &[Segment], horizon_axis: Axis, sky: Direction) -> Skyline {
        let mut buildings = Vec::with_capacity(segments.len());
        for seg in segments {
            let mut left = seg[0];
            let mut right = seg[1];
            if left[horizon_axis] > right[horizon_axis] {
                std::mem::swap(&mut left, &mut right);
            }

            let x1 = left[horizon_axis];
            let x2 = right[horizon_axis];
            let y1 = left[horizon_axis.other()] * sky.sign();
            let y2 = right[horizon_axis.other()] * sky.sign();

            if x1 < x2 {
                buildings.push(Building::new(x1, y1, y2, x2));
            }
        }
        Skyline { buildings: internal_build_skyline(buildings), sky }
    }

    /// Merges the skylines pointing to `sky` of all the pairs.
    pub fn from_skyline_pairs(skypairs: &[SkylinePair], sky: Direction) -> Skyline {
        let mut partials: VecDeque<Skyline> = skypairs.iter().map(|pair| pair[sky].clone()).collect();

        while partials.len() > 1 {
            let (Some(mut one), Some(two)) = (partials.pop_front(), partials.pop_front()) else { break };
            one.merge(&two);
            partials.push_back(one);
        }

        // Without any pair the skyline has no buildings at all, not even
        // the empty one, as upstream.
        let buildings = partials.pop_front().map_or_else(Vec::new, |s| s.buildings);
        Skyline { buildings, sky }
    }

    /// The skyline of a single box.  For a box that is empty on either
    /// axis the skyline has no buildings at all, not even the empty one,
    /// as upstream.
    pub fn from_box(b: &Box, horizon_axis: Axis, sky: Direction) -> Skyline {
        let mut buildings = Vec::new();
        if !b.is_empty_on(Axis::X) && !b.is_empty_on(Axis::Y) {
            buildings = single_skyline(Building::from_box(b, horizon_axis, sky));
        }
        Skyline { buildings, sky }
    }

    pub fn sky(&self) -> Direction {
        self.sky
    }

    pub fn direction(&self) -> Direction {
        self.sky
    }

    /// Moves the skyline along the axis orthogonal to the horizon.
    pub fn raise(&mut self, r: f64) {
        for b in &mut self.buildings {
            b.y_intercept = contract(self.sky.sign(), r, b.y_intercept);
        }
    }

    /// Moves the skyline along the horizon.
    pub fn shift(&mut self, s: f64) {
        for b in &mut self.buildings {
            b.x.left += s;
            b.x.right += s;
            b.y_intercept = contract(-s, b.slope, b.y_intercept);
        }
    }

    pub fn clear(&mut self) {
        self.buildings = empty_skyline();
    }

    pub fn merge(&mut self, other: &Skyline) {
        assert!(self.sky == other.sky, "merged skylines must have the same direction");

        if other.is_empty() {
            return;
        }

        if self.is_empty() {
            self.buildings = other.buildings.clone();
            return;
        }

        let mut dest = Vec::new();
        internal_merge_skyline(&other.buildings, &self.buildings, &mut dest);
        self.buildings = dest;
    }

    /// Makes the skyline at least `h` high everywhere.
    pub fn set_minimum_height(&mut self, h: f64) {
        let mut s = Skyline::new(self.sky);
        s.buildings[0].y_intercept = h * self.sky.sign();
        self.merge(&s);
    }

    /// The corners of the buildings; joining them draws the outline.
    pub fn to_points(&self, horizon_axis: Axis) -> Vec<Offset> {
        let mut out = Vec::with_capacity(2 * self.buildings.len());
        for b in &self.buildings {
            out.push(Offset::new(b.x.left, self.sky.sign() * b.height(b.x.left)));
            out.push(Offset::new(b.x.right, self.sky.sign() * b.height(b.x.right)));
        }
        if horizon_axis == Axis::Y {
            for p in &mut out {
                *p = p.swapped();
            }
        }
        out
    }

    fn describe(&self) -> String {
        self.buildings.iter().map(Building::describe).collect()
    }

    fn describe_points(&self) -> String {
        let mut out = String::new();
        for (i, p) in self.to_points(Axis::X).iter().enumerate() {
            out.push_str(&format!("({},{}){}", c_float(p.x), c_float(p.y), if i % 2 == 1 { "\n" } else { " " }));
        }
        out
    }

    pub fn print(&self) {
        print!("{}", self.describe());
    }

    pub fn print_points(&self) {
        print!("{}", self.describe_points());
    }

    /// The least distance by which `other`, pointing the opposite way,
    /// must be moved away so that the two skylines do not overlap.
    pub fn distance(&self, other: &Skyline, horizon_padding: f64) -> f64 {
        self.internal_distance(other, horizon_padding).0
    }

    /// The place on the horizon where the two skylines are closest.
    pub fn touching_point(&self, other: &Skyline, horizon_padding: f64) -> f64 {
        self.internal_distance(other, horizon_padding).1
    }

    /// Returns the distance and the touching point.
    fn internal_distance(&self, other: &Skyline, horizon_padding: f64) -> (f64, f64) {
        if horizon_padding == 0.0 {
            return self.internal_distance_unpadded(other);
        }

        // It is not necessary to pad `other` as well: doubling the padding
        // of this skyline has the same effect.
        self.padded(horizon_padding).internal_distance_unpadded(other)
    }

    fn internal_distance_unpadded(&self, other: &Skyline) -> (f64, f64) {
        assert!(self.sky == -other.sky, "the distance is defined for skylines of opposite directions");

        let (mut i, mut j) = (0, 0);
        let mut dist = -INFINITY;
        let mut start = -INFINITY;
        let mut touch = -INFINITY;
        while i < self.buildings.len() && j < other.buildings.len() {
            let (bi, bj) = (&self.buildings[i], &other.buildings[j]);
            let end = min(bi.x.right, bj.x.right);
            let start_dist = bi.height(start) + bj.height(start);
            let end_dist = bi.height(end) + bj.height(end);
            dist = max(dist, max(start_dist, end_dist));

            if end_dist == dist {
                touch = end;
            } else if start_dist == dist {
                touch = start;
            }

            if bi.x.right <= bj.x.right {
                i += 1;
            } else {
                j += 1;
            }
            start = end;
        }
        (dist, touch)
    }

    /// The skyline with every building widened by `horizon_padding` on
    /// both sides, with a 45-degree slope beyond that.
    pub fn padded(&self, horizon_padding: f64) -> Skyline {
        if horizon_padding < 0.0 {
            warn::warning("Cannot have negative horizon padding.  Junking.", "");
        }

        if horizon_padding <= 0.0 {
            return self.clone();
        }

        let mut pad_buildings = Vec::with_capacity(4 * self.buildings.len());
        for b in &self.buildings {
            if b.x.left > -INFINITY {
                let height = b.height(b.x.left);
                if height > -INFINITY {
                    // The sloped building that pads the left side.
                    let start = contract(-2.0, horizon_padding, b.x.left);
                    let end = b.x.left - horizon_padding;
                    pad_buildings.push(Building::new(start, height - horizon_padding, height, end));

                    // The flat building that pads the left side.
                    let start = b.x.left - horizon_padding;
                    let end = b.x.left;
                    pad_buildings.push(Building::new(start, height, height, end));
                }
            }

            if b.x.right < INFINITY {
                let height = b.height(b.x.right);
                if height > -INFINITY {
                    // The flat building that pads the right side.
                    let start = b.x.right;
                    let mut end = start + horizon_padding;
                    pad_buildings.push(Building::new(start, height, height, end));

                    // The sloped building that pads the right side.
                    let start = end;
                    end += horizon_padding;
                    pad_buildings.push(Building::new(start, height, height - horizon_padding, end));
                }
            }
        }

        // The padding buildings may overlap, so resolve that, and merge
        // them with the original.
        let pad_skyline = internal_build_skyline(pad_buildings);
        let mut padded = Skyline::new(self.sky);
        internal_merge_skyline(&pad_skyline, &self.buildings, &mut padded.buildings);
        padded
    }

    /// The height at `x`, which must be finite.
    pub fn height(&self, x: f64) -> f64 {
        assert!(!x.is_infinite(), "the height of a skyline is only defined at finite positions");
        let relevant_building = self.buildings.partition_point(|b| b.x.right < x);
        assert!(relevant_building < self.buildings.len(), "no building at this position");
        self.sky.sign() * self.buildings[relevant_building].height(x)
    }

    pub fn max_height(&self) -> f64 {
        let mut ret = -INFINITY;
        for b in &self.buildings {
            ret = max(ret, b.height(b.x.left));
            ret = max(ret, b.height(b.x.right));
        }
        self.sky.sign() * ret
    }

    pub fn max_height_position(&self) -> f64 {
        let mut s = Skyline::new(-self.sky);
        s.set_minimum_height(0.0);
        self.touching_point(&s, 0.0)
    }

    /// Start of the first building with any mass.
    pub fn left(&self) -> f64 {
        self.buildings.iter().find(|b| b.y_intercept > -INFINITY).map_or(INFINITY, |b| b.x.left)
    }

    /// End of the last building with any mass.
    pub fn right(&self) -> f64 {
        self.buildings.iter().rev().find(|b| b.y_intercept > -INFINITY).map_or(-INFINITY, |b| b.x.right)
    }

    pub fn is_empty(&self) -> bool {
        match self.buildings.first() {
            None => true,
            Some(b) => b.x.right == INFINITY && b.y_intercept == -INFINITY,
        }
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }
}

impl Object for Skyline {
    fn type_name(&self) -> &'static str {
        "Skyline"
    }
}

/// Two skylines of the same objects, pointing down (or left) and up (or
/// right).  Scheme sees it as a pair of two skyline objects.
#[derive(Clone, Debug, PartialEq)]
pub struct SkylinePair {
    skylines: [Skyline; 2],
}

impl Default for SkylinePair {
    fn default() -> SkylinePair {
        SkylinePair::new()
    }
}

impl SkylinePair {
    /// Two empty skylines.
    pub fn new() -> SkylinePair {
        SkylinePair { skylines: [Skyline::new(DOWN), Skyline::new(UP)] }
    }

    pub fn from_boxes(boxes: &[Box], a: Axis) -> SkylinePair {
        SkylinePair { skylines: [Skyline::from_boxes(boxes, a, DOWN), Skyline::from_boxes(boxes, a, UP)] }
    }

    pub fn from_segments(buildings: &[Segment], a: Axis) -> SkylinePair {
        SkylinePair { skylines: [Skyline::from_segments(buildings, a, DOWN), Skyline::from_segments(buildings, a, UP)] }
    }

    pub fn from_skyline_pairs(skypairs: &[SkylinePair]) -> SkylinePair {
        SkylinePair { skylines: [Skyline::from_skyline_pairs(skypairs, DOWN), Skyline::from_skyline_pairs(skypairs, UP)] }
    }

    pub fn from_box(b: &Box, a: Axis) -> SkylinePair {
        SkylinePair { skylines: [Skyline::from_box(b, a, DOWN), Skyline::from_box(b, a, UP)] }
    }

    /// The pair of the given skylines; `sky1` is the one for DOWN / LEFT.
    pub fn from_skylines(sky1: Skyline, sky2: Skyline) -> SkylinePair {
        SkylinePair { skylines: [sky1, sky2] }
    }

    pub fn left(&self) -> f64 {
        min(self[UP].left(), self[DOWN].left())
    }

    pub fn right(&self) -> f64 {
        max(self[UP].right(), self[DOWN].right())
    }

    pub fn raise(&mut self, r: f64) {
        self[UP].raise(r);
        self[DOWN].raise(r);
    }

    pub fn shift(&mut self, r: f64) {
        self[UP].shift(r);
        self[DOWN].shift(r);
    }

    pub fn pad(&mut self, r: f64) {
        if r == 0.0 {
            return;
        }
        for d in [UP, DOWN] {
            self[d] = self[d].padded(r);
        }
    }

    pub fn merge(&mut self, other: &SkylinePair) {
        self[UP].merge(&other[UP]);
        self[DOWN].merge(&other[DOWN]);
    }

    pub fn is_empty(&self) -> bool {
        self[UP].is_empty() && self[DOWN].is_empty()
    }

    pub fn print(&self) {
        self[UP].print();
        self[DOWN].print();
    }

    pub fn print_points(&self) {
        self[UP].print_points();
        self[DOWN].print_points();
    }

    /// `is_scm<Skyline_pair>`: a pair of two skylines, whatever their
    /// directions.
    pub fn is_scm(v: Value) -> bool {
        v.as_pair().is_some_and(|p| p.car().downcast::<Skyline>().is_some() && p.cdr().downcast::<Skyline>().is_some())
    }

    /// `from_scm<Skyline_pair>`: anything but a pair of skylines gives
    /// two empty skylines; skylines of the wrong direction are an error.
    pub fn from_value(v: Value) -> R<SkylinePair> {
        let Some(p) = v.as_pair() else { return Ok(SkylinePair::new()) };
        let Some(left) = p.car().downcast::<Skyline>() else { return Ok(SkylinePair::new()) };
        let Some(right) = p.cdr().downcast::<Skyline>() else { return Ok(SkylinePair::new()) };
        if left.sky() != DOWN {
            return error::misc("from_scm", "direction of first skyline in skyline pair must be DOWN/LEFT", &[]);
        }
        if right.sky() != UP {
            return error::misc("from_scm", "direction of second skyline in skyline pair must be UP/RIGHT", &[]);
        }
        Ok(SkylinePair::from_skylines(left.clone(), right.clone()))
    }

    pub fn to_value(&self) -> Value {
        Value::cons(self[LEFT].clone().to_value(), self[RIGHT].clone().to_value())
    }
}

impl Index<Direction> for SkylinePair {
    type Output = Skyline;
    fn index(&self, d: Direction) -> &Skyline {
        assert!(d != CENTER, "a skyline pair has no centre");
        &self.skylines[usize::from(d > CENTER)]
    }
}

impl IndexMut<Direction> for SkylinePair {
    fn index_mut(&mut self, d: Direction) -> &mut Skyline {
        assert!(d != CENTER, "a skyline pair has no centre");
        &mut self.skylines[usize::from(d > CENTER)]
    }
}

fn skyline_arg(subr: &str, pos: usize, v: Value) -> R<&'static Skyline> {
    assert_smob(subr, pos, v, "Skyline")
}

fn real_arg(subr: &str, pos: usize, v: Value) -> R<f64> {
    assert_type(number::is_real(v), subr, pos, v, "real number")?;
    Ok(to_real(v, 0.0))
}

fn axis_arg(subr: &str, pos: usize, v: Value) -> R<Axis> {
    match Axis::from_value(v) {
        Some(axis) => Ok(axis),
        None => type_error(subr, pos, v, "axis"),
    }
}

/// An optional horizon padding, which defaults to 0.
fn padding_arg(subr: &str, a: &[Value], i: usize) -> R<f64> {
    match a.get(i).copied().filter(|v| !v.is_undefined()) {
        Some(padding) => real_arg(subr, i + 1, padding),
        None => Ok(0.0),
    }
}

/// `scm_wrong_type_arg_msg` without an argument position.
fn wrong_type<T>(subr: &str, v: Value, expected: &str) -> R<T> {
    error::scm_error(
        sym!("wrong-type-arg"),
        subr,
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str(expected), v]),
        Value::list(&[v]),
    )
}

/// The segments of `ly:make-skyline`: a list of lists `(x1 y1 x2 y2)`.
fn segments_arg(segments: Value) -> R<Vec<Segment>> {
    const NAME: &str = "ly:make-skyline";
    let mut offs = Vec::new();
    for segment in segments.iter() {
        if segment.list_len() != Some(4) {
            return wrong_type(NAME, segment, "list of 4 numbers");
        }
        let coordinates: Vec<Value> = segment.iter().collect();
        if let Some(&bad) = coordinates.iter().find(|x| !number::is_real(**x)) {
            return wrong_type(NAME, bad, "real number");
        }
        let [x1, y1, x2, y2] = [0, 1, 2, 3].map(|i| to_real(coordinates[i], 0.0));
        if (x1.is_infinite() || x2.is_infinite()) && y1 != y2 {
            return error::misc(NAME, "building with infinite bound must be horizontal", &[]);
        }
        offs.push([Offset::new(x1, y1), Offset::new(x2, y2)]);
    }
    Ok(offs)
}

pub(crate) fn init() {
    smob_predicate!("ly:skyline?", Skyline);
    prim!("ly:skyline-touching-point", 2, 1, false, |a| {
        const SUBR: &str = "ly_skyline_touching_point";
        let sky = skyline_arg(SUBR, 1, a[0])?;
        let other = skyline_arg(SUBR, 2, a[1])?;
        let hp = padding_arg(SUBR, a, 2)?;
        Ok(Value::real(sky.touching_point(other, hp)))
    });
    prim!("ly:skyline-distance", 2, 1, false, |a| {
        const SUBR: &str = "ly_skyline_distance";
        let sky = skyline_arg(SUBR, 1, a[0])?;
        let other = skyline_arg(SUBR, 2, a[1])?;
        let hp = padding_arg(SUBR, a, 2)?;
        Ok(Value::real(sky.distance(other, hp)))
    });
    prim!("ly:skyline-max-height", 1, 0, false, |a| Ok(Value::real(skyline_arg("ly_skyline_max_height", 1, a[0])?.max_height())));
    prim!("ly:skyline-max-height-position", 1, 0, false, |a| {
        Ok(Value::real(skyline_arg("ly_skyline_max_height_position", 1, a[0])?.max_height_position()))
    });
    prim!("ly:skyline-height", 2, 0, false, |a| {
        let sky = skyline_arg("ly_skyline_height", 1, a[0])?;
        Ok(Value::real(sky.height(real_arg("ly_skyline_height", 2, a[1])?)))
    });
    prim!("ly:skyline-empty?", 1, 0, false, |a| Ok(Value::bool(skyline_arg("ly_skyline_empty_p", 1, a[0])?.is_empty())));
    prim!("ly:skyline-pad", 2, 0, false, |a| {
        let sky = skyline_arg("ly_skyline_pad", 1, a[0])?;
        Ok(sky.padded(real_arg("ly_skyline_pad", 2, a[1])?).to_value())
    });
    prim!("ly:make-skyline", 3, 0, false, |a| {
        const SUBR: &str = "ly_make_skyline";
        assert_type(a[0].is_list(), SUBR, 1, a[0], "list")?;
        // The segments are checked before the axis and the direction.
        let offs = segments_arg(a[0])?;
        let axis = axis_arg(SUBR, 2, a[1])?;
        assert_type(Direction::is_scm(a[2]), SUBR, 3, a[2], "direction")?;
        Ok(Skyline::from_segments(&offs, axis, Direction::from_value(a[2])).to_value())
    });
    prim!("ly:skyline->points", 2, 0, false, |a| {
        let sky = skyline_arg("ly_skyline_2_points", 1, a[0])?;
        let points = sky.to_points(axis_arg("ly_skyline_2_points", 2, a[1])?);
        Ok(Value::list(&points.into_iter().map(Offset::to_value).collect::<Vec<_>>()))
    });
    prim!("ly:skyline-merge", 2, 0, false, |a| {
        let sky1 = skyline_arg("ly_skyline_merge", 1, a[0])?;
        let sky2 = skyline_arg("ly_skyline_merge", 2, a[1])?;
        if sky1.sky() != sky2.sky() {
            return error::misc("ly:skyline-merge", "expecting skylines with the same direction", &[]);
        }
        let mut merged = sky1.clone();
        merged.merge(sky2);
        Ok(merged.to_value())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::harness::{Rng, check, flag, num};

    fn dump(out: &mut String, tag: &str, s: &Skyline) {
        out.push_str(&format!("{tag} {} {}", s.sky.0, s.buildings.len()));
        for b in &s.buildings {
            num(out, b.x.left);
            num(out, b.x.right);
            num(out, b.y_intercept);
            num(out, b.slope);
        }
        out.push('\n');
    }

    fn dump_scalars(out: &mut String, tag: &str, s: &Skyline) {
        out.push_str(tag);
        num(out, s.left());
        num(out, s.right());
        num(out, s.max_height());
        num(out, s.max_height_position());
        flag(out, s.is_empty());
        out.push_str(&format!(" {}\n", s.direction().0));
    }

    fn dump_pair(out: &mut String, tag: &str, p: &SkylinePair) {
        out.push_str(tag);
        num(out, p.left());
        num(out, p.right());
        flag(out, p.is_empty());
        out.push('\n');
        dump(out, "pair-down", &p[DOWN]);
        dump(out, "pair-up", &p[UP]);
    }

    fn make_box(x: (f64, f64), y: (f64, f64)) -> Box {
        Box::new(Interval::new(x.0, x.1), Interval::new(y.0, y.1))
    }

    fn special_cases() -> String {
        let mut out = String::new();
        dump(&mut out, "default", &Skyline::default());
        dump_pair(&mut out, "default-pair", &SkylinePair::new());

        // A skyline without any building: only these constructors make one.
        let mut nothing = Skyline::from_box(&Box::default(), Axis::X, UP);
        dump(&mut out, "nothing", &nothing);
        dump_scalars(&mut out, "nothing-scalars", &nothing);
        // Padding it reports a programming error and gives an empty skyline.
        dump(&mut out, "nothing-padded", &nothing.padded(1.0));
        let mut some = Skyline::from_box(&make_box((0.0, 1.0), (0.0, 2.0)), Axis::X, UP);
        some.merge(&nothing);
        dump(&mut out, "some", &some);
        nothing.merge(&some);
        dump(&mut out, "nothing-merged", &nothing);
        dump(&mut out, "no-pairs", &Skyline::from_skyline_pairs(&[], DOWN));
        dump_pair(&mut out, "no-pairs-pair", &SkylinePair::from_skyline_pairs(&[]));
        let one_pair = [SkylinePair::from_box(&make_box((0.0, 1.0), (0.0, 2.0)), Axis::X)];
        dump_pair(&mut out, "one-pair", &SkylinePair::from_skyline_pairs(&one_pair));

        // Only the exact empty interval makes a box empty: a box with
        // reversed ends is used as it is.
        let reversed = [make_box((0.0, 2.0), (0.0, 1.0)), make_box((3.0, 1.0), (0.0, 2.0)), make_box((4.0, 5.0), (3.0, -1.0))];
        dump_pair(&mut out, "reversed", &SkylinePair::from_boxes(&reversed, Axis::X));
        dump_pair(&mut out, "reversed-y", &SkylinePair::from_boxes(&reversed, Axis::Y));

        // Infinite boxes, and too steep a roof.
        let boxes =
            [make_box((-INFINITY, 0.0), (-1.0, 1.0)), make_box((2.0, INFINITY), (-INFINITY, 3.0)), make_box((-1.0, 5.0), (0.0, INFINITY))];
        dump_pair(&mut out, "infinite", &SkylinePair::from_boxes(&boxes, Axis::X));
        dump_pair(&mut out, "infinite-y", &SkylinePair::from_boxes(&boxes, Axis::Y));
        // An infinitely high building over an empty skyline: inf - inf.
        let infinite_up = Skyline::from_boxes(&boxes, Axis::X, UP);
        let empty_down = Skyline::new(DOWN);
        out.push_str("undefined-distance");
        num(&mut out, infinite_up.distance(&empty_down, 0.0));
        num(&mut out, infinite_up.touching_point(&empty_down, 0.0));
        num(&mut out, empty_down.distance(&infinite_up, 0.5));
        num(&mut out, empty_down.touching_point(&infinite_up, 0.5));
        out.push('\n');
        let steep = [[Offset::new(0.0, 0.0), Offset::new(1e-7, 1.0)], [Offset::new(3.0, 5.0), Offset::new(2.0, -5e6)]];
        let steep_sky = Skyline::from_segments(&steep, Axis::X, UP);
        dump(&mut out, "steep", &steep_sky);
        dump(&mut out, "steep-padded", &steep_sky.padded(0.25));
        dump(&mut out, "negative-padding", &steep_sky.padded(-1.0));

        // Roofs that cross although they are nearly parallel.
        let nearly_parallel = [
            [Offset::new(0.0, 0.0), Offset::new(10.0, 1.0)],
            [Offset::new(0.0, -0.0001), Offset::new(10.0, 1.0004)],
            [Offset::new(1.0, 0.5), Offset::new(9.0, 0.50001)],
        ];
        dump_pair(&mut out, "nearly-parallel", &SkylinePair::from_segments(&nearly_parallel, Axis::X));

        // Buildings: comparisons, also of parallel roofs.
        let flat = Building::new(0.0, 1.0, 1.0, 4.0);
        let rising = Building::new(1.0, 0.0, 3.0, 3.0);
        let left_end = Building::new(-INFINITY, 2.0, 2.0, 0.0);
        out.push_str("buildings");
        flag(&mut out, flat.above(&rising, 1.0));
        flag(&mut out, rising.above(&flat, 1.0));
        flag(&mut out, rising.above(&flat, 3.0));
        flag(&mut out, flat.above(&flat, 2.0));
        flag(&mut out, left_end.above(&flat, -INFINITY));
        flag(&mut out, flat.above(&left_end, INFINITY));
        out.push('\n');
        out
    }

    fn scenario(seed: i32) -> String {
        if seed < 0 {
            return special_cases();
        }
        let mut r = Rng::new(seed);
        let coarse = seed % 2 == 0;
        let range = if coarse { 6 } else { 500_000 };
        let denom = if coarse { 2.0 } else { 977.0 };
        let mut out = String::new();

        // Coarse boxes can have zero width or height, and often share
        // edges.  Some boxes are empty on one axis; the constructors must
        // skip them.
        let n = if coarse { r.below(13) } else { 24 + r.below(60) };
        let mut boxes = Vec::new();
        for _ in 0..n {
            let x0 = r.grid(range, denom);
            let width = if coarse { f64::from(r.below(5)) / 2.0 } else { f64::from(1 + r.below(20000)) / denom };
            let y0 = r.grid(range, denom);
            let height = if coarse { f64::from(r.below(5)) / 2.0 } else { f64::from(1 + r.below(20000)) / denom };
            let mut b = make_box((x0, x0 + width), (y0, y0 + height));
            match r.below(10) {
                0 => b.x.set_empty(),
                1 => b.y.set_empty(),
                _ => {}
            }
            boxes.push(b);
        }
        // Not a multiple of the coarse grid, so that the padding buildings
        // of different corners do not start at the same place.
        let pad = f64::from(1 + r.below(6)) / 7.0;
        let shift = r.grid(range, denom);
        let raise = r.grid(range, denom);

        for a in Axis::BOTH {
            for sky in [DOWN, UP] {
                let mut s = Skyline::from_boxes(&boxes, a, sky);
                dump(&mut out, "boxes", &s);
                dump_scalars(&mut out, "scalars", &s);
                let mut p = s.padded(pad);
                dump(&mut out, "padded", &p);
                p.shift(shift);
                p.raise(raise);
                dump(&mut out, "moved", &p);
                dump_scalars(&mut out, "moved-scalars", &p);
                s.set_minimum_height(raise);
                dump(&mut out, "minimum-height", &s);
                s.clear();
                dump(&mut out, "cleared", &s);
            }
            let mut sp = SkylinePair::from_boxes(&boxes, a);
            dump_pair(&mut out, "pair", &sp);
            sp.pad(pad);
            sp.shift(shift);
            sp.raise(raise);
            dump_pair(&mut out, "pair-moved", &sp);
        }

        let mut segments: [Vec<Segment>; 2] = [Vec::new(), Vec::new()];
        for segs in &mut segments {
            let m = if coarse { r.below(13) } else { 24 + r.below(60) };
            for _ in 0..m {
                let x1 = r.grid(range, denom);
                let y1 = r.grid(range, denom);
                let x2 = r.grid(range, denom);
                let y2 = r.grid(range, denom);
                segs.push([Offset::new(x1, y1), Offset::new(x2, y2)]);
            }
        }

        for a in Axis::BOTH {
            let mut up = Skyline::from_segments(&segments[0], a, UP);
            let down = Skyline::from_segments(&segments[1], a, DOWN);
            dump(&mut out, "segments-up", &up);
            dump(&mut out, "segments-down", &down);
            dump_scalars(&mut out, "up-scalars", &up);
            dump_scalars(&mut out, "down-scalars", &down);
            out.push_str("points");
            for p in down.to_points(a) {
                num(&mut out, p.x);
                num(&mut out, p.y);
            }
            out.push_str("\ndistance");
            num(&mut out, up.distance(&down, 0.0));
            num(&mut out, up.touching_point(&down, 0.0));
            num(&mut out, down.distance(&up, pad));
            num(&mut out, down.touching_point(&up, pad));
            out.push_str("\nheights");
            for _ in 0..6 {
                let x = r.grid(range, denom);
                num(&mut out, up.height(x));
                num(&mut out, down.height(x));
            }
            out.push('\n');
            let other_up = Skyline::from_segments(&segments[1], a, UP);
            up.merge(&other_up);
            dump(&mut out, "merged", &up);

            let pairs = [
                SkylinePair::from_boxes(&boxes, a),
                SkylinePair::from_segments(&segments[0], a),
                SkylinePair::from_segments(&segments[1], a),
            ];
            dump_pair(&mut out, "pairs", &SkylinePair::from_skyline_pairs(&pairs));
            let mut merged = SkylinePair::from_segments(&segments[0], a);
            merged.merge(&pairs[0]);
            dump_pair(&mut out, "pair-merged", &merged);
        }

        for b in boxes.iter().take(3) {
            dump(&mut out, "box", &Skyline::from_box(b, Axis::X, UP));
            dump(&mut out, "box", &Skyline::from_box(b, Axis::Y, DOWN));
            dump_pair(&mut out, "box-pair", &SkylinePair::from_box(b, Axis::Y));
        }
        out
    }

    #[test]
    fn agrees_with_upstream() {
        check("skyline", include_str!("../tests/cxx/skyline.expected"), scenario);
    }

    // Upstream defines these two inline, out of reach of the harness.
    #[test]
    fn building_height_and_intersection() {
        let rising = Building::new(1.0, 0.0, 3.0, 3.0);
        assert_eq!((rising.slope, rising.y_intercept), (1.5, -1.5));
        assert_eq!((rising.height(1.0), rising.height(2.0), rising.height(3.0)), (0.0, 1.5, 3.0));
        // At infinity the height is the intercept, whatever the slope.
        assert_eq!((rising.height(INFINITY), rising.height(-INFINITY)), (-1.5, -1.5));

        let flat = Building::new(0.0, 1.0, 1.0, 4.0);
        assert_eq!(flat.intersection_x(&rising), 2.5 / 1.5);
        assert_eq!(rising.intersection_x(&flat), -2.5 / -1.5);
        // Roofs that are parallel, or nearly so, count as intersecting
        // where the later building starts.
        assert_eq!(flat.intersection_x(&Building::new(2.0, 5.0, 5.0, 3.0)), 2.0);
        assert_eq!(flat.intersection_x(&Building::new(-1.0, 1.0, 1.0002, 3.0)), 0.0);
        assert_eq!(flat.intersection_x(&Building::new(-1.0, 0.0, 0.004, 3.0)), 999.0);

        // Too steep a roof becomes flat, at its higher end.
        let steep = Building::new(0.0, 0.0, 1.0, 1e-7);
        assert_eq!((steep.slope, steep.y_intercept), (0.0, 1.0));
        let b = make_box((0.0, 2.0), (1.0, 3.0));
        assert_eq!(Building::from_box(&b, Axis::X, UP).y_intercept, 3.0);
        assert_eq!(Building::from_box(&b, Axis::X, DOWN).y_intercept, -1.0);
        assert_eq!(Building::from_box(&b, Axis::Y, DOWN), Building { x: Interval::new(1.0, 3.0), y_intercept: -0.0, slope: 0.0 });
    }

    #[test]
    fn printing() {
        let s = Skyline::from_segments(&[[Offset::new(1.0, 0.0), Offset::new(3.0, 3.0)]], Axis::X, UP);
        assert_eq!(
            s.describe(),
            "0.000000 x + -inf from -inf to 1.000000\n1.500000 x + -1.500000 from 1.000000 to 3.000000\n0.000000 x + -inf from 3.000000 to inf\n"
        );
        assert_eq!(
            s.describe_points(),
            "(-inf,-inf) (1.000000,-inf)\n(1.000000,0.000000) (3.000000,3.000000)\n(3.000000,-inf) (inf,-inf)\n"
        );
        assert_eq!(c_float(f64::NAN), "nan");
    }

    #[test]
    fn scheme_objects() {
        let pair = SkylinePair::from_box(&make_box((0.0, 2.0), (1.0, 3.0)), Axis::X);
        let v = pair.to_value();
        assert_eq!(lilypot_scheme::write_string(v), "(#<Skyline> . #<Skyline>)");
        assert!(SkylinePair::is_scm(v));
        assert_eq!(SkylinePair::from_value(v), Ok(pair.clone()));

        // Anything but a pair of skylines reads as two empty skylines.
        let up = pair[UP].clone().to_value();
        for other in [Value::fixnum(1), up, Value::cons(up, Value::fixnum(1)), Value::cons(Value::fixnum(1), up)] {
            assert!(!SkylinePair::is_scm(other));
            assert_eq!(SkylinePair::from_value(other), Ok(SkylinePair::new()));
        }

        // The directions only matter when the pair is read.
        let down = pair[DOWN].clone().to_value();
        for (wrong, message) in [
            (Value::cons(up, up), "direction of first skyline in skyline pair must be DOWN/LEFT"),
            (Value::cons(down, down), "direction of second skyline in skyline pair must be UP/RIGHT"),
        ] {
            assert!(SkylinePair::is_scm(wrong));
            assert!(SkylinePair::from_value(wrong).is_err());
            let (key, args) = error::pending();
            assert_eq!(key, sym!("misc-error"));
            assert_eq!(lilypot_scheme::write_string(args), format!("(\"from_scm\" \"{message}\" () #f)"));
        }
    }

    // Upstream asserts these conditions and aborts.
    #[test]
    #[should_panic(expected = "finite positions")]
    fn height_at_infinity() {
        Skyline::new(UP).height(INFINITY);
    }

    #[test]
    #[should_panic(expected = "opposite directions")]
    fn distance_between_skylines_of_the_same_direction() {
        Skyline::new(UP).distance(&Skyline::new(UP), 0.0);
    }

    #[test]
    #[should_panic(expected = "same direction")]
    fn merging_skylines_of_different_directions() {
        Skyline::new(UP).merge(&Skyline::new(DOWN));
    }

    #[test]
    #[should_panic(expected = "must be flat")]
    fn sloped_building_of_infinite_length() {
        Building::new(0.0, 1.0, 2.0, INFINITY);
    }

    #[test]
    #[should_panic(expected = "no centre")]
    fn centre_of_a_skyline_pair() {
        let _ = &SkylinePair::new()[CENTER];
    }
}
