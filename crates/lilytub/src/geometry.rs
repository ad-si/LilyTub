//! Basic geometry: axes, directions, intervals, offsets and boxes
//! (flower/interval, flower/offset.cc, flower/box.cc).

use std::ops::{Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign};

use lilytub_scheme::{Value, number};

use crate::scm::to_real;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    X = 0,
    Y = 1,
}

impl Axis {
    pub const BOTH: [Axis; 2] = [Axis::X, Axis::Y];

    pub fn other(self) -> Axis {
        match self {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        }
    }

    /// `is_scm<Axis>` / `from_scm<Axis>`.
    pub fn from_value(v: Value) -> Option<Axis> {
        match v.as_fixnum()? {
            0 => Some(Axis::X),
            1 => Some(Axis::Y),
            _ => None,
        }
    }

    pub fn to_value(self) -> Value {
        Value::fixnum(self as i64)
    }
}

/// -1 (left/down), 0 (centre) or 1 (right/up).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub struct Direction(pub i32);

pub const LEFT: Direction = Direction(-1);
pub const RIGHT: Direction = Direction(1);
pub const DOWN: Direction = Direction(-1);
pub const UP: Direction = Direction(1);
pub const CENTER: Direction = Direction(0);
pub const START: Direction = Direction(-1);
pub const STOP: Direction = Direction(1);

impl Direction {
    /// `is_scm<Direction>`: an exact integer from -1 to 1.
    pub fn is_scm(v: Value) -> bool {
        v.as_fixnum().is_some_and(|n| (-1..=1).contains(&n))
    }

    /// `from_scm<Direction>`, falling back on the centre.
    pub fn from_value(v: Value) -> Direction {
        match v.as_fixnum() {
            Some(n) if (-1..=1).contains(&n) => Direction(n as i32),
            _ => CENTER,
        }
    }

    pub fn to_value(self) -> Value {
        Value::fixnum(self.0 as i64)
    }

    pub fn sign(self) -> f64 {
        self.0 as f64
    }
}

impl Neg for Direction {
    type Output = Direction;
    fn neg(self) -> Direction {
        Direction(-self.0)
    }
}

/// `sign (x)` as upstream defines it.
pub fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// A closed interval of reals; empty if `left > right`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Interval {
    pub left: f64,
    pub right: f64,
}

impl Interval {
    pub const EMPTY: Interval = Interval { left: f64::INFINITY, right: f64::NEG_INFINITY };

    pub fn new(left: f64, right: f64) -> Interval {
        Interval { left, right }
    }

    pub fn longest() -> Interval {
        Interval { left: f64::NEG_INFINITY, right: f64::INFINITY }
    }

    pub fn at(&self, d: Direction) -> f64 {
        if d.0 < 0 { self.left } else { self.right }
    }

    pub fn at_mut(&mut self, d: Direction) -> &mut f64 {
        if d.0 < 0 { &mut self.left } else { &mut self.right }
    }

    pub fn is_empty(&self) -> bool {
        self.left > self.right
    }

    pub fn set_empty(&mut self) {
        *self = Interval::EMPTY;
    }

    pub fn length(&self) -> f64 {
        if self.is_empty() { 0.0 } else { self.right - self.left }
    }

    pub fn center(&self) -> f64 {
        (self.left + self.right) / 2.0
    }

    /// The point at `x` on a scale where -1 is the left end and 1 the right.
    /// Clang fuses the left product wherever this inline function is used
    /// (every copy in LilyPond's binary).
    pub fn linear_combination(&self, x: f64) -> f64 {
        crate::misc::contract(1.0 - x, self.left, (x + 1.0) * self.right) * 0.5
    }

    pub fn inverse_linear_combination(&self, x: f64) -> f64 {
        (x - self.center()) / (self.length() * 0.5)
    }

    pub fn clamp(&self, t: f64) -> f64 {
        if !self.is_empty() {
            if t < self.left {
                return self.left;
            }
            if t > self.right {
                return self.right;
            }
        }
        t
    }

    pub fn contains(&self, r: f64) -> bool {
        r >= self.left && r <= self.right
    }

    pub fn distance(&self, t: f64) -> f64 {
        if t > self.right {
            t - self.right
        } else if t < self.left {
            self.left - t
        } else {
            0.0
        }
    }

    pub fn unite(&mut self, h: Interval) {
        self.left = h.left.min(self.left);
        self.right = h.right.max(self.right);
    }

    pub fn intersect(&mut self, h: Interval) {
        self.left = h.left.max(self.left);
        self.right = h.right.min(self.right);
    }

    pub fn add_point(&mut self, p: f64) {
        self.left = self.left.min(p);
        self.right = self.right.max(p);
    }

    pub fn widen(&mut self, t: f64) {
        self.left -= t;
        self.right += t;
    }

    pub fn translate(&mut self, t: f64) {
        self.left += t;
        self.right += t;
    }

    pub fn negate(&mut self) {
        (self.left, self.right) = (-self.right, -self.left);
    }

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
    }

    /// Unites with `h` after moving `h` far enough in direction `d` that it
    /// keeps `padding` distance.
    pub fn unite_disjoint(&mut self, mut h: Interval, padding: f64, d: Direction) {
        let translation = d.sign() * (crate::misc::contract(d.sign(), padding, self.at(d)) - h.at(-d));
        if translation > 0.0 {
            h.translate(translation);
        }
        self.unite(h);
    }

    /// `from_scm<Interval>`: a pair of numbers.
    pub fn from_value(v: Value) -> Interval {
        match v.as_pair() {
            Some(p) => Interval::new(to_real(p.car(), 0.0), to_real(p.cdr(), 0.0)),
            None => Interval::EMPTY,
        }
    }

    pub fn to_value(self) -> Value {
        Value::cons(Value::real(self.left), Value::real(self.right))
    }
}

impl Default for Interval {
    fn default() -> Interval {
        Interval::EMPTY
    }
}

impl MulAssign<f64> for Interval {
    fn mul_assign(&mut self, r: f64) {
        if !self.is_empty() {
            self.left *= r;
            self.right *= r;
            if r < 0.0 {
                self.swap();
            }
        }
    }
}

impl Mul<f64> for Interval {
    type Output = Interval;
    fn mul(mut self, r: f64) -> Interval {
        self *= r;
        self
    }
}

impl Add<f64> for Interval {
    type Output = Interval;
    fn add(mut self, t: f64) -> Interval {
        self.translate(t);
        self
    }
}

/// `is_number_pair`.
pub fn is_number_pair(v: Value) -> bool {
    v.as_pair().is_some_and(|p| number::is_number(p.car()) && number::is_number(p.cdr()))
}

/// A point or vector in the plane.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Offset {
    pub x: f64,
    pub y: f64,
}

impl Offset {
    pub fn new(x: f64, y: f64) -> Offset {
        Offset { x, y }
    }

    pub fn length(&self) -> f64 {
        self.x.hypot(self.y)
    }

    pub fn is_sane(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// Angle in degrees, computed so that multiples of 45 are exact.
    pub fn angle_degrees(&self) -> f64 {
        let atan2d = |y: f64, x: f64| y.atan2(x) * (180.0 / std::f64::consts::PI);
        let (x, y) = (self.x, self.y);
        if y < 0.0 {
            if 2.0 * x < -y {
                if -x > -2.0 * y {
                    return -180.0 + atan2d(-y, -x);
                } else if -2.0 * x >= -y {
                    return -135.0 + atan2d(x - y, -y - x);
                } else {
                    return -90.0 + atan2d(x, -y);
                }
            } else if x <= -2.0 * y {
                return -45.0 + atan2d(x + y, x - y);
            }
        } else if y > 0.0 {
            if 2.0 * x < y {
                if -x > 2.0 * y {
                    return 180.0 - atan2d(y, -x);
                } else if -2.0 * x >= y {
                    return 135.0 - atan2d(x + y, y - x);
                } else {
                    return 90.0 - atan2d(x, y);
                }
            } else if x <= 2.0 * y {
                return 45.0 - atan2d(x - y, x + y);
            }
        } else {
            return if x < 0.0 { 180.0 } else { 0.0 };
        }
        atan2d(y, x)
    }

    /// The unit vector in this direction.
    pub fn direction(&self) -> Offset {
        let d = *self;
        if d.x.is_infinite() {
            if !d.y.is_infinite() {
                return Offset::new(if d.x > 0.0 { 1.0 } else { -1.0 }, 0.0);
            }
        } else if d.y.is_infinite() {
            return Offset::new(0.0, if d.y > 0.0 { 1.0 } else { -1.0 });
        } else if d.x == 0.0 && d.y == 0.0 {
            return d;
        }
        d / self.length()
    }

    pub fn swapped(&self) -> Offset {
        Offset::new(self.y, self.x)
    }

    /// `from_scm<Offset>`: a pair of numbers.
    pub fn from_value(v: Value) -> Offset {
        match v.as_pair() {
            Some(p) => Offset::new(to_real(p.car(), 0.0), to_real(p.cdr(), 0.0)),
            None => Offset::default(),
        }
    }

    pub fn to_value(self) -> Value {
        Value::cons(Value::real(self.x), Value::real(self.y))
    }
}

/// The unit vector at `angle` degrees, exact at multiples of 90.
pub fn offset_directed(angle: f64) -> Offset {
    let rad = |deg: f64| deg * std::f64::consts::PI / 180.0;
    let mut angle = angle;
    if angle <= -360.0 || angle >= 360.0 {
        angle %= 360.0;
    }
    if angle <= -180.0 {
        angle += 360.0;
    } else if angle > 180.0 {
        angle -= 360.0;
    }
    if angle > 0.0 {
        if angle > 90.0 {
            Offset::new(rad(90.0 - angle).sin(), rad(180.0 - angle).sin())
        } else {
            Offset::new(rad(90.0 - angle).sin(), rad(angle).sin())
        }
    } else if angle < -90.0 {
        Offset::new(rad(90.0 + angle).sin(), rad(-180.0 - angle).sin())
    } else {
        Offset::new(rad(90.0 + angle).sin(), rad(angle).sin())
    }
}

/// Multiplication as complex numbers.  LilyPond's binary fuses the left
/// product of each component into the addition (seen in its disassembly).
pub fn complex_multiply(z1: Offset, z2: Offset) -> Offset {
    if z2.y.is_infinite() {
        return Offset::default();
    }
    Offset::new(crate::misc::contract(z1.x, z2.x, -(z1.y * z2.y)), crate::misc::contract(z1.x, z2.y, z1.y * z2.x))
}

// Clang contracts the expressions of these inline functions wherever they
// are used (seen in Lookup::round_polygon and fit_factor).
pub fn dot_product(a: Offset, b: Offset) -> f64 {
    crate::misc::contract(a.x, b.x, a.y * b.y)
}

pub fn cross_product(a: Offset, b: Offset) -> f64 {
    crate::misc::contract(a.x, b.y, -(a.y * b.x))
}

impl Index<Axis> for Offset {
    type Output = f64;
    fn index(&self, a: Axis) -> &f64 {
        match a {
            Axis::X => &self.x,
            Axis::Y => &self.y,
        }
    }
}

impl IndexMut<Axis> for Offset {
    fn index_mut(&mut self, a: Axis) -> &mut f64 {
        match a {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
        }
    }
}

impl Add for Offset {
    type Output = Offset;
    fn add(self, o: Offset) -> Offset {
        Offset::new(self.x + o.x, self.y + o.y)
    }
}

impl AddAssign for Offset {
    fn add_assign(&mut self, o: Offset) {
        *self = *self + o;
    }
}

impl Sub for Offset {
    type Output = Offset;
    fn sub(self, o: Offset) -> Offset {
        Offset::new(self.x - o.x, self.y - o.y)
    }
}

impl SubAssign for Offset {
    fn sub_assign(&mut self, o: Offset) {
        *self = *self - o;
    }
}

impl Neg for Offset {
    type Output = Offset;
    fn neg(self) -> Offset {
        Offset::new(-self.x, -self.y)
    }
}

impl Mul<f64> for Offset {
    type Output = Offset;
    fn mul(self, r: f64) -> Offset {
        Offset::new(self.x * r, self.y * r)
    }
}

impl Mul<Offset> for f64 {
    type Output = Offset;
    fn mul(self, o: Offset) -> Offset {
        o * self
    }
}

/// Offsets multiply as complex numbers.
impl Mul for Offset {
    type Output = Offset;
    fn mul(self, o: Offset) -> Offset {
        complex_multiply(self, o)
    }
}

impl MulAssign<f64> for Offset {
    fn mul_assign(&mut self, r: f64) {
        *self = *self * r;
    }
}

/// Division multiplies by the reciprocal, as upstream does; the results
/// differ from true division in the last digit.
impl Div<f64> for Offset {
    type Output = Offset;
    fn div(self, r: f64) -> Offset {
        self * (1.0 / r)
    }
}

impl DivAssign<f64> for Offset {
    fn div_assign(&mut self, r: f64) {
        *self = *self / r;
    }
}

/// An axis-aligned rectangle.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Box {
    pub x: Interval,
    pub y: Interval,
}

impl Box {
    pub fn new(x: Interval, y: Interval) -> Box {
        Box { x, y }
    }

    /// Empty on both axes.
    pub fn is_empty(&self) -> bool {
        self.is_empty_on(Axis::X) && self.is_empty_on(Axis::Y)
    }

    /// Whether the extent along `a` is exactly the empty interval.  As
    /// upstream, an interval that merely has its ends reversed does not
    /// count.
    pub fn is_empty_on(&self, a: Axis) -> bool {
        self[a].left == Interval::EMPTY.left && self[a].right == Interval::EMPTY.right
    }

    pub fn set_empty(&mut self) {
        self.x.set_empty();
        self.y.set_empty();
    }

    pub fn translate(&mut self, o: Offset) {
        for a in Axis::BOTH {
            if !self.is_empty_on(a) {
                self[a].translate(o[a]);
            }
        }
    }

    pub fn unite(&mut self, b: Box) {
        self.x.unite(b.x);
        self.y.unite(b.y);
    }

    pub fn intersect(&mut self, b: Box) {
        self.x.intersect(b.x);
        self.y.intersect(b.y);
    }

    pub fn add_point(&mut self, o: Offset) {
        self.x.add_point(o.x);
        self.y.add_point(o.y);
    }

    pub fn widen(&mut self, x: f64, y: f64) {
        self.x.widen(x);
        self.y.widen(y);
    }

    pub fn scale(&mut self, s: f64) {
        self.x *= s;
        self.y *= s;
    }

    pub fn center(&self) -> Offset {
        Offset::new(self.x.center(), self.y.center())
    }

    pub fn area(&self) -> f64 {
        self.x.length() * self.y.length()
    }

    pub fn contains(&self, o: Offset) -> bool {
        self.x.contains(o.x) && self.y.contains(o.y)
    }
}

impl Index<Axis> for Box {
    type Output = Interval;
    fn index(&self, a: Axis) -> &Interval {
        match a {
            Axis::X => &self.x,
            Axis::Y => &self.y,
        }
    }
}

impl IndexMut<Axis> for Box {
    fn index_mut(&mut self, a: Axis) -> &mut Interval {
        match a {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals() {
        let mut i = Interval::new(1.0, 3.0);
        assert_eq!(i.length(), 2.0);
        assert_eq!(i.linear_combination(-1.0), 1.0);
        assert_eq!(i.linear_combination(0.0), 2.0);
        assert_eq!(i.linear_combination(1.0), 3.0);
        i *= -2.0;
        assert_eq!(i, Interval::new(-6.0, -2.0));
        assert!(Interval::EMPTY.is_empty());
        assert_eq!(Interval::EMPTY.length(), 0.0);
        let mut e = Interval::EMPTY;
        e.add_point(2.0);
        assert_eq!(e, Interval::new(2.0, 2.0));
    }

    #[test]
    fn offsets() {
        assert_eq!(Offset::new(1.0, 1.0).angle_degrees(), 45.0);
        assert_eq!(Offset::new(0.0, -2.0).angle_degrees(), -90.0);
        assert_eq!(Offset::new(-1.0, 0.0).angle_degrees(), 180.0);
        assert_eq!(offset_directed(90.0), Offset::new(0.0, 1.0));
        assert_eq!(offset_directed(180.0), Offset::new(-1.0, 0.0));
        assert_eq!(offset_directed(-90.0), Offset::new(0.0, -1.0));
        assert_eq!(offset_directed(450.0), Offset::new(0.0, 1.0));
        assert_eq!(Offset::new(3.0, 4.0).length(), 5.0);
        assert_eq!(Offset::new(0.0, 5.0).direction(), Offset::new(0.0, 1.0));
    }
}

/// A pair of values indexed by direction (`Drul_array<T>`): one for LEFT
/// or DOWN and one for RIGHT or UP.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Drul<T>(pub [T; 2]);

impl<T> Drul<T> {
    pub fn new(left: T, right: T) -> Drul<T> {
        Drul([left, right])
    }

    pub fn front(&self) -> &T {
        &self.0[0]
    }

    pub fn back(&self) -> &T {
        &self.0[1]
    }
}

fn drul_index(d: Direction) -> usize {
    assert!(d.0 == -1 || d.0 == 1, "a Drul is indexed with a non-zero direction");
    if d.0 == -1 { 0 } else { 1 }
}

impl<T> Index<Direction> for Drul<T> {
    type Output = T;
    fn index(&self, d: Direction) -> &T {
        &self.0[drul_index(d)]
    }
}

impl<T> IndexMut<Direction> for Drul<T> {
    fn index_mut(&mut self, d: Direction) -> &mut T {
        &mut self.0[drul_index(d)]
    }
}

impl Drul<f64> {
    /// `from_scm<Drul_array<Real>> (v, fallback)`: a pair of real numbers.
    pub fn from_value(v: Value, fallback: Drul<f64>) -> Drul<f64> {
        match v.as_pair() {
            Some(p) if number::is_real(p.car()) && number::is_real(p.cdr()) => Drul::new(to_real(p.car(), 0.0), to_real(p.cdr(), 0.0)),
            _ => fallback,
        }
    }

    /// `scale_drul`.
    pub fn scale(&mut self, x: f64) {
        self.0[0] *= x;
        self.0[1] *= x;
    }
}

impl Drul<bool> {
    /// `from_scm<Drul_array<bool>> (v, Drul_array<bool> ())`: a pair of
    /// booleans, of which only `#t` counts as true.
    pub fn from_value(v: Value) -> Drul<bool> {
        let is_bool = |x: Value| x == Value::TRUE || x == Value::FALSE;
        match v.as_pair() {
            Some(p) if is_bool(p.car()) && is_bool(p.cdr()) => Drul::new(p.car() == Value::TRUE, p.cdr() == Value::TRUE),
            _ => Drul::new(false, false),
        }
    }
}

/// `minmax (d, a, b)` (flower/include/direction.hh): `std::max` for a
/// positive direction, else `std::min`, with their treatment of NaN.
pub fn minmax(d: Direction, a: f64, b: f64) -> f64 {
    if d == UP {
        if a < b { b } else { a }
    } else if b < a {
        b
    } else {
        a
    }
}
