//! Cubic Bézier curves (lily/bezier.cc, lily/bezier-bow.cc,
//! lily/bezier-scheme.cc).

use std::f64::consts::PI;
use std::sync::OnceLock;

use lilytub_scheme::{R, Value, number, prim};

use crate::geometry::{Axis, Direction, Interval, LEFT, Offset, RIGHT, complex_multiply, offset_directed};
use crate::misc::contract;
use crate::polynomial::Polynomial;
use crate::scm::{assert_type, to_real};
use crate::warn;

const BINOMIAL_COEFFICIENT_3: [f64; 4] = [1.0, 3.0, 3.0, 1.0];

pub const CONTROL_COUNT: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bezier {
    pub control: [Offset; CONTROL_COUNT],
}

pub fn scale_points(points: &mut [Offset], x: f64, y: f64) {
    for p in points {
        p[Axis::X] *= x;
        p[Axis::Y] *= y;
    }
}

pub fn rotate_points(points: &mut [Offset], degrees: f64) {
    let rot = offset_directed(degrees);
    for p in points {
        *p = complex_multiply(rot, *p);
    }
}

pub fn translate_points(points: &mut [Offset], o: Offset) {
    for p in points {
        *p += o;
    }
}

/// Removes all numbers outside [0, 1].
fn filter_solutions(mut sol: Vec<f64>) -> Vec<f64> {
    sol.retain(|&t| (0.0..=1.0).contains(&t));
    sol
}

/// `binom(3, j) t^j (1-t)^(3-j)` as a polynomial in t.
fn bernstein(j: usize) -> Polynomial {
    let t = Polynomial::power(j as u32, &Polynomial::new(0.0, 1.0));
    let one_minus_t = Polynomial::power(3 - j as u32, &Polynomial::new(1.0, -1.0));
    Polynomial::multiply(&t.scaled(BINOMIAL_COEFFICIENT_3[j]), &one_minus_t)
}

impl Bezier {
    /// Whether `v` is a list of exactly four pairs of real numbers.
    pub fn is_scm(mut v: Value) -> bool {
        for _ in 0..CONTROL_COUNT {
            let Some(cell) = v.as_pair() else { return false };
            match cell.car().as_pair() {
                Some(point) if number::is_real(point.car()) && number::is_real(point.cdr()) => {}
                _ => return false,
            }
            v = cell.cdr();
        }
        v.is_nil()
    }

    /// Reads up to four control points; missing ones are zero.
    pub fn from_value(v: Value) -> Bezier {
        let mut b = Bezier::default();
        for (slot, point) in b.control.iter_mut().zip(v.iter()) {
            *slot = Offset::from_value(point);
        }
        b
    }

    pub fn to_value(&self) -> Value {
        Value::list(&self.control.map(Offset::to_value))
    }

    pub fn get_other_coordinate(&self, a: Axis, x: f64) -> f64 {
        match self.solve_point(a, x).first() {
            Some(&t) => self.curve_coordinate(t, a.other()),
            None => {
                warn::programming_error("no solution found for Bezier intersection", "");
                0.0
            }
        }
    }

    pub fn get_other_coordinates(&self, a: Axis, x: f64) -> Vec<f64> {
        let other = a.other();
        self.solve_point(a, x).into_iter().map(|t| self.curve_coordinate(t, other)).collect()
    }

    pub fn curve_coordinate(&self, t: f64, a: Axis) -> f64 {
        let mut tj = 1.0;
        let mut one_min_tj = [1.0; 4];
        for i in 1..4 {
            one_min_tj[i] = one_min_tj[i - 1] * (1.0 - t);
        }
        let mut r = 0.0;
        for j in 0..4 {
            r = contract(self.control[j][a] * BINOMIAL_COEFFICIENT_3[j] * tj, one_min_tj[3 - j], r);
            tj *= t;
        }
        r
    }

    pub fn curve_point(&self, t: f64) -> Offset {
        let mut tj = 1.0;
        let mut one_min_tj = [1.0; 4];
        for i in 1..4 {
            one_min_tj[i] = one_min_tj[i - 1] * (1.0 - t);
        }
        let mut o = Offset::default();
        for j in 0..4 {
            o += self.control[j] * BINOMIAL_COEFFICIENT_3[j] * tj * one_min_tj[3 - j];
            tj *= t;
        }
        o
    }

    /// Direction of the curve at `t`; normalized unless zero or indefinite.
    pub fn dir_at_point(&self, t: f64) -> Offset {
        let mut second_order = [Offset::default(); 3];
        for i in 0..3 {
            second_order[i] = ((self.control[i + 1] - self.control[i]) * t) + self.control[i];
        }
        let mut third_order = [Offset::default(); 2];
        for i in 0..2 {
            third_order[i] = ((second_order[i + 1] - second_order[i]) * t) + second_order[i];
        }
        (third_order[1] - third_order[0]).direction()
    }

    pub fn polynomial(&self, a: Axis) -> Polynomial {
        // The sum of the scaled Bernstein polynomials, added up in the
        // same order as `Polynomial::add_assign` would.
        static BASIS: OnceLock<[[f64; CONTROL_COUNT]; CONTROL_COUNT]> = OnceLock::new();
        let basis = BASIS.get_or_init(|| {
            std::array::from_fn(|j| {
                let b = bernstein(j);
                std::array::from_fn(|i| b.coefs.get(i).copied().unwrap_or(0.0))
            })
        });
        let mut coefs = [0.0; CONTROL_COUNT];
        for (j, control) in self.control.iter().enumerate() {
            let fact = control[a];
            for (c, b) in coefs.iter_mut().zip(&basis[j]) {
                *c += b * fact;
            }
        }
        Polynomial { coefs: coefs.to_vec() }
    }

    /// Finds t such that the derivative is proportional to `deriv`.
    pub fn solve_derivative(&self, deriv: Offset) -> Vec<f64> {
        let mut xp = self.polynomial(Axis::X);
        let mut yp = self.polynomial(Axis::Y);
        xp.differentiate();
        yp.differentiate();
        let mut combine = xp.scaled(deriv[Axis::Y]);
        combine.sub_assign(&yp.scaled(deriv[Axis::X]));
        filter_solutions(combine.solve())
    }

    /// Finds t such that `curve_point(t)[ax] == coordinate`.
    pub fn solve_point(&self, ax: Axis, coordinate: f64) -> Vec<f64> {
        let mut p = self.polynomial(ax);
        p.coefs[0] -= coordinate;
        filter_solutions(p.solve())
    }

    /// For the portion of the curve between `l` and `r` along `ax`, the
    /// bounding box limit in direction `d` along the other axis.  Without
    /// such a portion, reports an error and returns 0.
    pub fn minmax(&self, ax: Axis, l: f64, r: f64, d: Direction) -> f64 {
        let bx = ax.other();

        // The curve could hit its limit along `bx` at points where it is
        // parallel to `ax`,
        let mut vec = Offset::new(0.0, 0.0);
        vec[ax] = 1.0;
        let mut sols = self.solve_derivative(vec);
        // or at its endpoints (taken just inside the ends, so that an
        // endpoint is evaluated if it falls within rounding error of `l` or
        // `r` and the curve lies inside),
        sols.push(0.999);
        sols.push(0.001);

        let mut iv = Interval::EMPTY;
        for &t in sols.iter().rev() {
            let p = self.curve_point(t);
            if p[ax] >= l && p[ax] <= r {
                iv.add_point(p[bx]);
            }
        }

        // or at intersections of the curve with the bounding lines.
        let lr = Interval::new(l, r);
        for dir in [LEFT, RIGHT] {
            for &v in self.get_other_coordinates(ax, lr.at(dir)).iter().rev() {
                iv.add_point(v);
            }
        }

        if iv.is_empty() {
            warn::programming_error("Bezier curve does not cross region of concern", "");
            return 0.0;
        }
        iv.at(d)
    }

    /// Bounding box dimensions along `a`.
    pub fn extent(&self, a: Axis) -> Interval {
        let mut d = Offset::default();
        d[a.other()] = 1.0;
        let mut iv = Interval::EMPTY;
        let mut sols = self.solve_derivative(d);
        sols.push(1.0);
        sols.push(0.0);
        for &t in sols.iter().rev() {
            let o = self.curve_point(t);
            iv.unite(Interval::new(o[a], o[a]));
        }
        iv
    }

    pub fn control_point_extent(&self, a: Axis) -> Interval {
        let mut ext = Interval::EMPTY;
        for p in self.control.iter().rev() {
            ext.add_point(p[a]);
        }
        ext
    }

    pub fn scale(&mut self, x: f64, y: f64) {
        scale_points(&mut self.control, x, y);
    }

    pub fn rotate(&mut self, degrees: f64) {
        rotate_points(&mut self.control, degrees);
    }

    pub fn translate(&mut self, o: Offset) {
        translate_points(&mut self.control, o);
    }

    pub fn is_sane(&self) -> bool {
        self.control.iter().all(|c| c.length().is_finite())
    }

    pub fn reverse(&mut self) {
        self.control.reverse();
    }

    /// Splits the curve at `t` with de Casteljau's algorithm.
    pub fn subdivide(&self, t: f64) -> (Bezier, Bezier) {
        let mut p = [[Offset::default(); CONTROL_COUNT]; CONTROL_COUNT];
        for i in 0..CONTROL_COUNT {
            p[i][CONTROL_COUNT - 1] = self.control[i];
        }
        for j in (0..CONTROL_COUNT - 1).rev() {
            for i in 0..CONTROL_COUNT - 1 {
                p[i][j] = p[i][j + 1] + t * (p[i + 1][j + 1] - p[i][j + 1]);
            }
        }
        let mut left = Bezier::default();
        let mut right = Bezier::default();
        for i in 0..CONTROL_COUNT {
            left.control[i] = p[0][CONTROL_COUNT - 1 - i];
            right.control[i] = p[i][i];
        }
        (left, right)
    }

    /// The portion of the curve from `t_min` to `t_max`.
    pub fn extract(&self, t_min: f64, t_max: f64) -> Bezier {
        if t_min < 0.0 || t_max > 1.0 {
            warn::programming_error("bezier extract arguments outside of limits: curve may have bad shape", "");
        }
        if t_min >= t_max {
            warn::programming_error("lower bezier extract value not less than upper value: curve may have bad shape", "");
        }
        let upper = if t_min == 0.0 { *self } else { self.subdivide(t_min).1 };
        if t_max == 1.0 { upper } else { upper.subdivide((t_max - t_min) / (1.0 - t_min)).0 }
    }
}

fn f0_1(x: f64) -> f64 {
    2.0 / PI * (PI * x / 2.0).atan()
}

/// Height of a slur of the given width: proportional to the width for
/// small widths, rising asymptotically to `h_inf`.
pub fn slur_height(width: f64, h_inf: f64, r_0: f64) -> f64 {
    f0_1(width * r_0 / h_inf) * h_inf
}

/// Returns `(indent, height)` of the inner control points of a slur.
pub fn get_slur_indent_height(width: f64, h_inf: f64, r_0: f64) -> (f64, f64) {
    let max_fraction = 1.0 / 3.1;
    let height = slur_height(width, h_inf, r_0);
    let q = 2.0 * h_inf / max_fraction;
    let indent = 2.0 * h_inf - q * q * max_fraction / (width + q);
    (indent, height)
}

pub fn slur_shape(width: f64, h_inf: f64, r_0: f64) -> Bezier {
    let (indent, height) = get_slur_indent_height(width, h_inf, r_0);
    Bezier { control: [Offset::new(0.0, 0.0), Offset::new(indent, height), Offset::new(width - indent, height), Offset::new(width, 0.0)] }
}

fn bezier_arg(subr: &str, pos: usize, v: Value) -> R<Bezier> {
    assert_type(Bezier::is_scm(v), subr, pos, v, "list of four number pairs")?;
    Ok(Bezier::from_value(v))
}

pub(crate) fn init() {
    prim!("ly:bezier-extent", 2, 0, false, |a| {
        let b = bezier_arg("ly_bezier_extent", 1, a[0])?;
        let Some(axis) = Axis::from_value(a[1]) else {
            return crate::scm::type_error("ly_bezier_extent", 2, a[1], "axis");
        };
        Ok(b.extent(axis).to_value())
    });
    prim!("ly:bezier-extract", 3, 0, false, |a| {
        let b = bezier_arg("ly_bezier_extract", 1, a[0])?;
        assert_type(number::is_real(a[1]), "ly_bezier_extract", 2, a[1], "real number")?;
        assert_type(number::is_real(a[2]), "ly_bezier_extract", 3, a[2], "real number")?;
        Ok(b.extract(to_real(a[1], 0.0), to_real(a[2], 0.0)).to_value())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve() -> Bezier {
        Bezier { control: [Offset::new(0.0, 0.0), Offset::new(1.0, 2.0), Offset::new(3.0, 2.0), Offset::new(4.0, 0.0)] }
    }

    #[test]
    fn evaluation() {
        let b = curve();
        assert_eq!(b.curve_point(0.0), b.control[0]);
        assert_eq!(b.curve_point(1.0), b.control[3]);
        assert_eq!(b.curve_point(0.5), Offset::new(2.0, 1.5));
        assert_eq!(b.curve_coordinate(0.5, Axis::Y), 1.5);
        for a in Axis::BOTH {
            assert!((b.polynomial(a).eval(0.3) - b.curve_point(0.3)[a]).abs() < 1e-12);
        }
    }

    #[test]
    fn extents() {
        let b = curve();
        let y = b.extent(Axis::Y);
        assert_eq!((y.left, y.right), (0.0, 1.5));
        let x = b.extent(Axis::X);
        assert_eq!((x.left, x.right), (0.0, 4.0));
        assert!((b.get_other_coordinate(Axis::X, 2.0) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn extraction() {
        let b = curve();
        let part = b.extract(0.25, 0.75);
        for (t, u) in [(0.0, 0.25), (0.5, 0.5), (1.0, 0.75)] {
            let (p, q) = (part.curve_point(t), b.curve_point(u));
            assert!((p - q).length() < 1e-12);
        }
        assert_eq!(b.extract(0.0, 1.0), b);
    }
}
