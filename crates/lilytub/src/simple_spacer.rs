//! A simple spacing constraint solver (lily/simple-spacer.cc,
//! lily/simple-spacer-scheme.cc).
//!
//! The approach: stretch the line uniformly until none of the constraints
//! (rods) block; it then is very wide.  Compress until the next
//! constraint blocks, and mark the springs over the constrained part as
//! non-active.  Repeat with the smaller set of active springs, until all
//! constraints block or the line is as short as desired.
//!
//! This is much simpler and much faster than full-scale constrained
//! quadratic programming, at the price of lines that are not always as
//! dense as possible.
//!
//! A positive force expands, a negative force compresses.
//!
//! The second half of the file applies the solver to the columns of a
//! score: `get_line_forces` for all possible lines at once, as line
//! breaking needs them, and `get_line_configuration` for one line.

use lilytub_scheme::{R, Value, error, number, prim, sym};

use crate::cxx_sort;
use crate::geometry::{Axis, Direction, Interval, LEFT, RIGHT};
use crate::grob::{ColumnXPositions, PaperColumn};
use crate::layout::spaceable_grob;
use crate::layout::spacing_interface::null_dereference;
use crate::scm::{assert_type, to_bool};
use crate::spring::{Spring, max, to_double};
use crate::warn;

/// The outcome of spacing a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solution {
    pub force: f64,
    pub fits: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SimpleSpacer {
    springs: Vec<Spring>,
}

impl SimpleSpacer {
    pub fn new() -> SimpleSpacer {
        SimpleSpacer::default()
    }

    /// The springs from `left` up to `right`; none if `left >= right`.
    /// Panics if `right` is beyond the last spring, where upstream reads
    /// past the end of its array.
    fn range(&self, left: usize, right: usize) -> &[Spring] {
        if left < right { &self.springs[left..right] } else { &[] }
    }

    fn rod_force(&self, left: usize, right: usize, dist: f64) -> f64 {
        let ideal_length = self.range_ideal_len(left, right);
        let stiffness = self.range_stiffness(left, right, dist > ideal_length);

        // Nothing we can do here.
        if stiffness.is_infinite() {
            return stiffness;
        }

        self.range_solve(left, right, dist, false).force
    }

    /// Requires the springs from `left` up to `right` to be at least
    /// `dist` long together.
    pub fn add_rod(&mut self, left: usize, right: usize, dist: f64) {
        if !dist.is_finite() {
            warn::programming_error("ignoring weird minimum distance", "");
            return;
        }

        if self.range_len(left, right, f64::NEG_INFINITY) > dist {
            return;
        }

        let block_force = self.rod_force(left, right, dist);
        if block_force.is_infinite() {
            let spring_dist = self.range_ideal_len(left, right);
            if spring_dist < dist {
                // The subtraction wraps around for left > right, as it
                // does upstream; the factor is then not used.
                let factor = if spring_dist != 0.0 { dist / spring_dist } else { dist / right.wrapping_sub(left) as f64 };

                if left < right {
                    for spring in &mut self.springs[left..right] {
                        if spring_dist > 0.0 {
                            spring.set_ideal_distance(spring.ideal_distance() * factor);
                        } else {
                            spring.set_ideal_distance(factor);
                        }
                    }
                }
            }
            return;
        }
        if left < right {
            for spring in &mut self.springs[left..right] {
                spring.set_blocking_force(max(block_force, spring.blocking_force()));
            }
        }
    }

    fn range_len(&self, left: usize, right: usize, force: f64) -> f64 {
        let mut d = 0.0;
        for spring in self.range(left, right) {
            d += spring.length(force);
        }
        d
    }

    fn range_ideal_len(&self, left: usize, right: usize) -> f64 {
        let mut d = 0.0;
        for spring in self.range(left, right) {
            d += spring.ideal_distance();
        }
        d
    }

    fn range_stiffness(&self, left: usize, right: usize, stretch: bool) -> f64 {
        let mut den = 0.0;
        for spring in self.range(left, right) {
            den += if stretch { spring.inverse_stretch_strength() } else { spring.inverse_compress_strength() };
        }
        1.0 / den
    }

    /// The length of the whole line under `force`.
    pub fn configuration_length(&self, force: f64) -> f64 {
        self.range_len(0, self.springs.len(), force)
    }

    /// The maximum force that causes any spring to block.
    fn range_max_block_force(&self, left: usize, right: usize) -> f64 {
        let mut result = 0.0;
        for spring in self.range(left, right) {
            result = max(result, spring.blocking_force());
        }
        result
    }

    /// Finds the force under which the line is `line_len` long.
    pub fn solve(&self, line_len: f64, ragged: bool) -> Solution {
        self.range_solve(0, self.springs.len(), line_len, ragged)
    }

    fn range_solve(&self, left: usize, right: usize, line_len: f64, ragged: bool) -> Solution {
        let max_block_force = self.range_max_block_force(left, right);
        let max_block_force_len = self.range_len(left, right, max_block_force);

        let mut sol = if max_block_force_len < line_len {
            self.expand_line(left, right, line_len, max_block_force_len, max_block_force)
        } else if max_block_force_len > line_len {
            self.compress_line(left, right, line_len, max_block_force_len, max_block_force)
        } else {
            Solution { force: max_block_force, fits: true }
        };

        if ragged && sol.force < 0.0 {
            sol.fits = false;
        }

        sol
    }

    fn expand_line(&self, left: usize, right: usize, line_len: f64, max_block_force_len: f64, max_block_force: f64) -> Solution {
        let mut inv_hooke = 0.0;
        for spring in self.range(left, right) {
            inv_hooke += spring.inverse_stretch_strength();
        }

        // Avoid a division by zero: if the springs are infinitely stiff,
        // report a very large stretching force.
        if inv_hooke == 0.0 {
            inv_hooke = 1e-6;
        }

        Solution { force: (line_len - max_block_force_len) / inv_hooke + max_block_force, fits: true }
    }

    fn compress_line(&self, left: usize, right: usize, line_len: f64, max_block_force_len: f64, max_block_force: f64) -> Solution {
        // Being here does not mean that the line will actually be
        // compressed (as in, a negative force), because we start out with
        // a stretched line.  Check which it is, to know which spring
        // constant to use.
        let neutral_length = self.range_len(left, right, 0.0);
        let compressed = neutral_length > line_len;
        let flexibility = |spring: &Spring| if compressed { spring.inverse_compress_strength() } else { spring.inverse_stretch_strength() };

        let mut cur = Solution { force: if compressed { 0.0 } else { max_block_force }, fits: true };
        let mut cur_len = if compressed { neutral_length } else { max_block_force_len };

        // `spring_pointer_greater`.  The order of springs with equal
        // blocking forces, and with it the last digits of the result, is
        // libc++'s.
        let mut sorted_springs: Vec<&Spring> = self.range(left, right).iter().collect();
        cxx_sort::sort_by_less(&mut sorted_springs, |a, b| a.greater_than(b));

        // inv_hooke is the total flexibility of the currently active springs.
        let mut inv_hooke = 0.0;
        let mut i = sorted_springs.len();
        while i > 0 && sorted_springs[i - 1].blocking_force() < cur.force {
            inv_hooke += flexibility(sorted_springs[i - 1]);
            i -= 1;
        }
        // i now indexes the first active spring.
        while i < sorted_springs.len() {
            let sp = sorted_springs[i];

            if sp.blocking_force().is_infinite() {
                break;
            }

            let block_dist = (cur.force - sp.blocking_force()) * inv_hooke;
            if cur_len - block_dist < line_len {
                cur.force += (line_len - cur_len) / inv_hooke;
                return cur;
            }

            cur_len -= block_dist;
            inv_hooke -= flexibility(sp);
            cur.force = sp.blocking_force();
            i += 1;
        }

        cur.fits = false;
        cur
    }

    pub fn add_spring(&mut self, sp: Spring) {
        self.springs.push(sp);
    }

    /// The positions of the objects under `force`, the first being at 0.
    pub fn spring_positions(&self, force: f64, ragged: bool) -> Vec<f64> {
        let mut ret = vec![0.0];
        let mut back = 0.0;
        for spring in &self.springs {
            back += spring.length(if ragged && force > 0.0 { 0.0 } else { force });
            ret.push(back);
        }
        ret
    }

    pub fn force_penalty(&self, line_len: f64, force: f64, ragged: bool) -> f64 {
        // For ragged-right, do not penalise according to the force, but
        // according to the amount of whitespace after the end of the line.
        if ragged {
            return max(0.0, line_len - self.configuration_length(0.0));
        }

        // Use a convex compression penalty.
        let f = force;
        f - if f < 0.0 { f * f * f * f * 2.0 } else { 0.0 }
    }
}

// ---- spacing the columns of a score ------------------------------------------------------

/// `Rod_description`: a rod from the column that owns the description
/// to the column with index `right`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RodDescription {
    pub right: usize,
    pub dist: f64,
}

impl RodDescription {
    pub fn new(right: usize, d: f64) -> RodDescription {
        RodDescription { right, dist: d }
    }
}

/// `Column_description`: what the spacer needs to know about a column.
#[derive(Clone, Debug)]
pub struct ColumnDescription {
    pub rods: Vec<RodDescription>,
    /// The rods to use instead if they end at the last column of the line.
    pub end_rods: Vec<RodDescription>,
    pub spring: Spring,
    pub end_spring: Spring,

    pub break_permission: Value,
    pub keep_inside_line: Interval,
}

impl Default for ColumnDescription {
    fn default() -> ColumnDescription {
        ColumnDescription {
            rods: Vec::new(),
            end_rods: Vec::new(),
            spring: Spring::default(),
            end_spring: Spring::default(),
            break_permission: Value::NIL,
            keep_inside_line: Interval::EMPTY,
        }
    }
}

fn is_loose(g: PaperColumn) -> R<bool> {
    Ok(g.get_object(sym!("between-cols"))?.is_pair())
}

fn maybe_find_prebroken_piece(col: PaperColumn, d: Direction) -> PaperColumn {
    col.find_prebroken_piece(d).unwrap_or(col)
}

fn next_spaceable_column(list: &[PaperColumn], starting: usize) -> R<Option<PaperColumn>> {
    for col in list.iter().skip(starting + 1) {
        if !is_loose(*col)? {
            return Ok(Some(*col));
        }
    }
    Ok(None)
}

/// `get_column_description`: the springs and rods that start at
/// `cols[col_index]`.
pub fn get_column_description(cols: &[PaperColumn], col_index: usize, line_starter: bool) -> R<ColumnDescription> {
    let mut col = cols[col_index];
    if line_starter {
        col = maybe_find_prebroken_piece(col, RIGHT);
    }

    let mut description = ColumnDescription::default();
    let next_col = next_spaceable_column(cols, col_index)?;
    if let Some(next_col) = next_col {
        description.spring = spaceable_grob::get_spring(col, next_col.grob())?;
    }

    if col_index + 1 < cols.len() {
        let end_col = cols[col_index + 1].find_prebroken_piece(LEFT);
        if let Some(end_col) = end_col {
            description.end_spring = spaceable_grob::get_spring(col, end_col.grob())?;
        }
    }

    let mut s = spaceable_grob::get_minimum_distances(col.grob())?;
    while let Some(cell) = s.as_pair() {
        let entry = cell.car();
        if let Some(other) = PaperColumn::unsmob(entry.car()?) {
            let j = col_index + cols[col_index..].partition_point(|c| PaperColumn::rank_less(*c, other));
            if j != cols.len() && cols[j].get_rank() == other.get_rank() {
                let dist = to_double(entry.cdr()?)?;
                if cols[j] == other {
                    description.rods.push(RodDescription::new(j, dist));
                } else {
                    // It must end at the LEFT prebroken piece.  See
                    // Spanner::set_spacing_rods on how to deal with not
                    // knowing yet whether the line ends there.
                    description.end_rods.push(RodDescription::new(j, dist));
                }
            }
        } else {
            warn::programming_error("minimum-distances holds an object that is not a paper column", "");
        }
        s = cell.cdr();
    }

    if !line_starter && col.get_property_bool(sym!("keep-inside-line"))? {
        description.keep_inside_line = col.extent(Some(col.grob()), Axis::X)?;
    }

    description.break_permission = col.get_property(sym!("line-break-permission"))?;
    Ok(description)
}

/// `get_line_forces`: the forces for all (start, end) combinations of
/// breakable columns, as a vector of dimensions `breaks.len () *
/// breaks.len ()`: the force for (start, end) is at `start_break_index *
/// breaks.len () + end_break_index`.  A combination that does not fit
/// has an infinite force.
pub fn get_line_forces(columns: &[PaperColumn], line_len: f64, indent: f64, ragged: bool) -> R<Vec<f64>> {
    let mut breaks: Vec<usize> = Vec::new();
    let mut non_loose: Vec<PaperColumn> = Vec::new();
    let mut cols: Vec<ColumnDescription> = Vec::new();
    let force_break = sym!("force");

    for col in columns {
        if !is_loose(*col)? || PaperColumn::is_breakable(col.grob())? {
            non_loose.push(*col);
        }
    }

    breaks.push(0);
    cols.push(ColumnDescription::default());
    for i in 1..non_loose.len().saturating_sub(1) {
        if PaperColumn::is_breakable(non_loose[i].grob())? {
            breaks.push(cols.len());
        }

        cols.push(get_column_description(&non_loose, i, false)?);
    }
    breaks.push(cols.len());
    let mut force = vec![f64::INFINITY; breaks.len() * breaks.len()];

    for b in 0..breaks.len() - 1 {
        // Upstream reads the array unchecked.
        if breaks[b] >= non_loose.len() {
            return null_dereference("get_line_forces", "a score without columns");
        }
        cols[breaks[b]] = get_column_description(&non_loose, breaks[b], true)?;
        let st = breaks[b];

        for c in b + 1..breaks.len() {
            let end = breaks[c];
            let mut spacer = SimpleSpacer::new();

            for col in &cols[breaks[b]..end - 1] {
                spacer.add_spring(col.spring);
            }
            spacer.add_spring(cols[end - 1].end_spring);

            for (i, col) in cols.iter().enumerate().take(end).skip(breaks[b]) {
                for rod in &col.rods {
                    if rod.right < end {
                        spacer.add_rod(i - st, rod.right - st, rod.dist);
                    }
                }
                for rod in &col.end_rods {
                    if rod.right == end {
                        spacer.add_rod(i - st, end - st, rod.dist);
                    }
                }
                if !col.keep_inside_line.is_empty() {
                    spacer.add_rod(i - st, end - st, col.keep_inside_line.at(RIGHT));
                    spacer.add_rod(0, i - st, -col.keep_inside_line.at(LEFT));
                }
            }
            let sol = spacer.solve(if b == 0 { line_len - indent } else { line_len }, ragged);
            force[b * breaks.len() + c] = spacer.force_penalty(line_len, sol.force, ragged);

            if !sol.fits {
                if c == b + 1 {
                    force[b * breaks.len() + c] = -200000.0;
                } else {
                    force[b * breaks.len() + c] = f64::INFINITY;
                }
                break;
            }
            if end < cols.len() && cols[end].break_permission == force_break {
                break;
            }
        }
    }
    Ok(force)
}

/// `get_line_configuration`: the positions of the columns of the line
/// from `columns[0]` to the last of `columns`.
pub fn get_line_configuration(columns: &[PaperColumn], line_len: f64, indent: f64, ragged: bool) -> R<ColumnXPositions> {
    const FUNCTION: &str = "get_line_configuration";
    let mut cols: Vec<ColumnDescription> = Vec::new();
    let mut spacer = SimpleSpacer::new();
    let mut ret = ColumnXPositions::default();

    // Upstream stores null pointers for bounds that are not broken, and
    // fails when it describes the columns.
    let (Some(first), Some(last)) = (columns.first(), columns.last()) else { return null_dereference(FUNCTION, "a line without columns") };
    let Some(first) = first.find_prebroken_piece(RIGHT) else { return null_dereference(FUNCTION, "a line start that is not broken") };
    ret.cols.push(first);
    for col in columns.iter().take(columns.len() - 1).skip(1) {
        if is_loose(*col)? {
            ret.loose_cols.push(*col);
        } else {
            ret.cols.push(*col);
        }
    }
    let Some(last) = last.find_prebroken_piece(LEFT) else { return null_dereference(FUNCTION, "a line end that is not broken") };
    ret.cols.push(last);

    // The line-ending column is in the column list already, so the end_
    // fields of the column descriptions can be ignored.
    for i in 0..ret.cols.len() - 1 {
        cols.push(get_column_description(&ret.cols, i, i == 0)?);
        spacer.add_spring(cols[i].spring);
    }
    for (i, col) in cols.iter().enumerate() {
        for rod in &col.rods {
            spacer.add_rod(i, rod.right, rod.dist);
        }

        if !col.keep_inside_line.is_empty() {
            spacer.add_rod(i, cols.len(), col.keep_inside_line.at(RIGHT));
            spacer.add_rod(0, i, -col.keep_inside_line.at(LEFT));
        }
    }

    let sol = spacer.solve(line_len, ragged);
    ret.force = spacer.force_penalty(line_len, sol.force, ragged);
    ret.config = spacer.spring_positions(sol.force, ragged);
    for position in &mut ret.config {
        *position += indent;
    }

    ret.satisfies_constraints = sol.fits;

    // Check whether the breaking constraints are met.
    for col in ret.cols.iter().take(ret.cols.len() - 1).skip(1) {
        let p = col.get_property(sym!("line-break-permission"))?;
        if p == sym!("force") {
            ret.satisfies_constraints = false;
        }
    }

    Ok(ret)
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

/// Guile's `c[ad]+r`: follows `path` (applied right to left) from `v`.
fn cxr(name: &str, path: &str, v: Value) -> R {
    let mut cur = v;
    for step in path.bytes().rev() {
        let Some(p) = cur.as_pair() else { return wrong_type(name, cur, "pair") };
        cur = if step == b'a' { p.car() } else { p.cdr() };
    }
    Ok(cur)
}

/// `from_scm<vsize>` (`scm_to_ulong`).
fn to_vsize(v: Value) -> R<u64> {
    if !number::is_exact_integer(v) {
        return wrong_type("", v, "exact integer");
    }
    let parsed = if number::sign(v) == Some(-1) { None } else { number::to_string_radix(v, 10).and_then(|s| s.parse::<u64>().ok()) };
    match parsed {
        Some(n) => Ok(n),
        None => error::scm_error(
            sym!("out-of-range"),
            "",
            "Value out of range ~S to< ~S: ~S",
            Value::list(&[Value::fixnum(0), number::parse("18446744073709551615", 10).unwrap_or(Value::FALSE), v]),
            Value::list(&[v]),
        ),
    }
}

/// `ly:solve-spring-rod-problem`.
fn solve_spring_rod_problem(springs: Value, rods: Value, length: Value, ragged: Value) -> R {
    const SUBR: &str = "ly_solve_spring_rod_problem";
    let len = springs.list_len();
    if len == Some(0) {
        return Ok(Value::list(&[Value::real(0.0), Value::real(0.0)]));
    }

    // Upstream checks the lists with SCM_ASSERT_TYPE, which really
    // reports the C function name.  As upstream: an empty list of rods is
    // refused, and both lists are reported as the first argument.
    if len.is_none() {
        return error::wrong_type_expecting(SUBR, 1, "list of springs", springs);
    }
    if rods.list_len().is_none_or(|n| n == 0) {
        return error::wrong_type_expecting(SUBR, 1, "list of rods", rods);
    }
    assert_type(number::is_number(length), SUBR, 3, length, "number")?;

    let is_ragged = to_bool(ragged);
    let mut spacer = SimpleSpacer::new();
    for s in springs.iter() {
        let ideal = to_double(cxr("caar", "a", s)?)?;
        let inv_hooke = to_double(cxr("cadar", "ad", s)?)?;

        let mut sp = Spring::new(ideal, 0.0);
        sp.set_inverse_compress_strength(inv_hooke);
        sp.set_inverse_stretch_strength(inv_hooke);

        spacer.add_spring(sp);
    }

    for entry in rods.iter() {
        // Upstream uses the unchecked C accessors here and crashes on
        // malformed rods; these are Scheme errors instead.
        let l = to_vsize(entry.car()?)?;
        let r = to_vsize(cxr("cadr", "ad", entry)?)?;
        let distance = to_double(cxr("cddr", "dd", entry)?.car()?)?;

        // Upstream reads past the end of the springs for such a rod.
        if distance.is_finite() && l < r && r > spacer.springs.len() as u64 {
            return error::out_of_range(SUBR, 2, entry);
        }
        spacer.add_rod(l as usize, r as usize, distance);
    }

    let sol = spacer.solve(to_double(length)?, is_ragged);
    let posns = spacer.spring_positions(sol.force, is_ragged);

    let force_return = if sol.fits { Value::real(sol.force) } else { Value::FALSE };
    let positions: Vec<Value> = posns.into_iter().map(Value::real).collect();
    Ok(Value::cons(force_return, Value::list(&positions)))
}

pub(crate) fn init() {
    prim!("ly:solve-spring-rod-problem", 4, 0, false, |a| solve_spring_rod_problem(a[0], a[1], a[2], a[3]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::harness::{Rng, check, flag, num};

    fn dump(out: &mut String, spacer: &SimpleSpacer) {
        out.push_str(&format!("springs {}\n", spacer.springs.len()));
        for s in &spacer.springs {
            out.push_str("spring");
            num(out, s.ideal_distance());
            num(out, s.min_distance());
            num(out, s.inverse_stretch_strength());
            num(out, s.inverse_compress_strength());
            num(out, s.blocking_force());
            out.push('\n');
        }
    }

    fn scenario(seed: i32) -> String {
        let mut r = Rng::new(seed);
        // With many springs, upstream's result depends on how std::sort
        // orders springs with equal blocking forces, so big scenarios
        // avoid such ties: no rods, and strengths that make equal blocking
        // forces improbable.
        let big = seed % 4 == 3;
        let mut out = String::new();

        let mut spacer = SimpleSpacer::new();
        let n = if big { 24 + r.below(40) } else { r.below(9) };
        for _ in 0..n {
            if big {
                let ideal = f64::from(1 + r.below(100_000)) / 977.0;
                let min_dist = f64::from(r.below(100_000)) / 977.0;
                let stretch = f64::from(1 + r.below(100_000)) / 977.0;
                let compress = f64::from(1 + r.below(100_000)) / 977.0;
                let mut sp = Spring::new(ideal, min_dist);
                sp.set_inverse_stretch_strength(stretch);
                sp.set_inverse_compress_strength(compress);
                spacer.add_spring(sp);
            } else {
                let ideal = f64::from(r.below(41)) / 8.0;
                let min_dist = f64::from(r.below(41)) / 8.0;
                let mode = r.below(4);
                let strength = f64::from(r.below(8)) / 4.0;
                let mut sp = Spring::new(ideal, min_dist);
                if mode == 1 || mode == 3 {
                    sp.set_inverse_compress_strength(strength);
                }
                if mode == 2 || mode == 3 {
                    sp.set_inverse_stretch_strength(strength);
                }
                spacer.add_spring(sp);
            }
        }

        if !big {
            let rods = r.below(6);
            for _ in 0..rods {
                // The ends can be equal or in the wrong order.
                let left = r.below(n + 1);
                let right = r.below(n + 1);
                let kind = r.below(12);
                let mut dist = f64::from(r.below(81)) / 4.0;
                match kind {
                    0 => dist = f64::INFINITY,
                    1 => dist = -dist,
                    2 => dist = f64::NAN,
                    _ => {}
                }
                spacer.add_rod(left as usize, right as usize, dist);
            }
        }
        dump(&mut out, &spacer);

        for _ in 0..5 {
            let mut line_len = f64::from(r.below(401)) / 8.0;
            if big {
                line_len *= 40.0;
            }
            match r.below(16) {
                0 => line_len = f64::INFINITY,
                1 => line_len = 0.0,
                _ => {}
            }
            let ragged = r.below(2) == 1;

            let sol = spacer.solve(line_len, ragged);
            out.push_str("solve");
            num(&mut out, line_len);
            flag(&mut out, ragged);
            num(&mut out, sol.force);
            flag(&mut out, sol.fits);
            num(&mut out, spacer.force_penalty(line_len, sol.force, ragged));
            num(&mut out, spacer.configuration_length(sol.force));
            out.push_str("\npositions");
            for p in spacer.spring_positions(sol.force, ragged) {
                num(&mut out, p);
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn agrees_with_upstream() {
        check("simple-spacer", include_str!("../tests/cxx/simple-spacer.expected"), scenario);
    }

    fn spacer(springs: &[(f64, f64)]) -> SimpleSpacer {
        let mut spacer = SimpleSpacer::new();
        for &(ideal, min_dist) in springs {
            spacer.add_spring(Spring::new(ideal, min_dist));
        }
        spacer
    }

    #[test]
    fn stretching_and_compressing() {
        let s = spacer(&[(2.0, 1.0), (2.0, 1.0)]);
        assert_eq!(s.solve(4.0, false), Solution { force: 0.0, fits: true });
        assert_eq!(s.solve(8.0, false), Solution { force: 1.0, fits: true });
        assert_eq!(s.solve(3.0, false), Solution { force: -0.5, fits: true });
        assert_eq!(s.spring_positions(-0.5, false), [0.0, 1.5, 3.0]);
        // Nothing can be shorter than the minimum distances.
        assert_eq!(s.solve(1.0, false), Solution { force: -1.0, fits: false });
        // A ragged line is never compressed, nor stretched.
        assert_eq!(s.solve(3.0, true), Solution { force: -0.5, fits: false });
        assert_eq!(s.spring_positions(1.0, true), [0.0, 2.0, 4.0]);
        assert_eq!(s.force_penalty(10.0, 1.0, true), 6.0);
        assert_eq!(s.force_penalty(10.0, -1.0, false), -3.0);
        assert_eq!(s.configuration_length(1.0), 8.0);
    }

    // Where upstream crashes or reads outside its array, the Scheme
    // procedure reports an error.
    #[test]
    fn rods_upstream_cannot_handle() {
        let list = |items: &[i64]| Value::list(&items.iter().map(|&n| Value::fixnum(n)).collect::<Vec<_>>());
        let springs = Value::list(&[list(&[1, 1]), list(&[2, 2])]);
        let solve = |rods: Value| solve_spring_rod_problem(springs, rods, Value::fixnum(10), Value::FALSE);
        let key = || error::pending().0;

        assert!(solve(Value::list(&[list(&[0, 2, 1])])).is_ok());
        // A rod that ends beyond the last spring.
        assert!(solve(Value::list(&[list(&[0, 3, 1])])).is_err());
        assert_eq!(key(), sym!("out-of-range"));
        assert!(solve(Value::list(&[list(&[2, 3, 1])])).is_err());
        assert_eq!(key(), sym!("out-of-range"));
        // Backwards it selects no springs, as upstream.
        assert!(solve(Value::list(&[list(&[3, 0, 1])])).is_ok());
        assert!(solve(Value::list(&[list(&[7, 7, 1])])).is_ok());
        // Rods that are not lists of three elements.
        assert!(solve(Value::list(&[list(&[0, 1])])).is_err());
        assert_eq!(key(), sym!("wrong-type-arg"));
        assert!(solve(list(&[5])).is_err());
        assert_eq!(key(), sym!("wrong-type-arg"));
    }

    #[test]
    fn rods() {
        let mut s = spacer(&[(2.0, 1.0), (2.0, 1.0), (2.0, 1.0)]);
        s.add_rod(0, 2, 6.0);
        assert_eq!(s.springs[0].min_distance(), 3.0);
        assert_eq!(s.springs[1].min_distance(), 3.0);
        assert_eq!(s.springs[2].min_distance(), 1.0);
        // Ends in the wrong order select no springs.
        let before = s.clone();
        s.add_rod(2, 0, 100.0);
        assert_eq!(s.springs, before.springs);
        // Without flexibility the ideal distances are scaled instead.
        let mut stiff = spacer(&[(1.0, 1.0), (3.0, 3.0)]);
        for spring in &mut stiff.springs {
            spring.set_inverse_stretch_strength(0.0);
        }
        stiff.add_rod(0, 2, 8.0);
        assert_eq!(stiff.springs[0].ideal_distance(), 2.0);
        assert_eq!(stiff.springs[1].ideal_distance(), 6.0);
    }
}
