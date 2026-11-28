//! `Interval_t<T>` for element types other than `Real`
//! (flower/include/interval.hh, flower/include/interval-traits.hh): column
//! and system ranks (`vsize`) and moments.  `crate::geometry::Interval` is
//! the `Real` instance.

use lilytub_scheme::Value;

use crate::geometry::Direction;
use crate::moment::Moment;

/// `Interval_traits<T>`: the bounds of the empty and of the full interval.
pub trait IntervalBound: Copy + PartialOrd {
    fn max_bound() -> Self;
    fn min_bound() -> Self;
}

impl IntervalBound for usize {
    fn max_bound() -> usize {
        usize::MAX
    }
    fn min_bound() -> usize {
        usize::MIN
    }
}

impl IntervalBound for i32 {
    fn max_bound() -> i32 {
        i32::MAX
    }
    fn min_bound() -> i32 {
        // As upstream: the negated maximum, not the type's minimum.
        -i32::MAX
    }
}

impl IntervalBound for Moment {
    fn max_bound() -> Moment {
        Moment::INFINITY
    }
    fn min_bound() -> Moment {
        -Moment::INFINITY
    }
}

/// The closed interval [left, right]; empty if `left > right`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct IntervalT<T> {
    pub left: T,
    pub right: T,
}

/// `Interval_t<vsize>`, also known upstream as `System_rank_interval`.
pub type RankInterval = IntervalT<usize>;

/// `Slice`: an interval of integers, e.g. of staff positions or beam counts.
pub type Slice = IntervalT<i32>;

impl<T: IntervalBound> Default for IntervalT<T> {
    /// The empty interval.
    fn default() -> IntervalT<T> {
        IntervalT { left: T::max_bound(), right: T::min_bound() }
    }
}

impl<T: IntervalBound> IntervalT<T> {
    pub fn new(left: T, right: T) -> IntervalT<T> {
        IntervalT { left, right }
    }

    pub fn empty() -> IntervalT<T> {
        IntervalT::default()
    }

    /// The degenerate interval holding one point.
    pub fn point(m: T) -> IntervalT<T> {
        IntervalT { left: m, right: m }
    }

    pub fn longest() -> IntervalT<T> {
        IntervalT { left: T::min_bound(), right: T::max_bound() }
    }

    pub fn at(&self, d: Direction) -> T {
        if d.0 < 0 { self.left } else { self.right }
    }

    pub fn at_mut(&mut self, d: Direction) -> &mut T {
        if d.0 < 0 { &mut self.left } else { &mut self.right }
    }

    pub fn is_empty(&self) -> bool {
        self.left > self.right
    }

    pub fn set_empty(&mut self) {
        *self = IntervalT::default();
    }

    pub fn set_full(&mut self) {
        *self = IntervalT::longest();
    }

    pub fn unite(&mut self, h: IntervalT<T>) {
        if h.left < self.left {
            self.left = h.left;
        }
        if h.right > self.right {
            self.right = h.right;
        }
    }

    pub fn intersect(&mut self, h: IntervalT<T>) {
        if h.left > self.left {
            self.left = h.left;
        }
        if h.right < self.right {
            self.right = h.right;
        }
    }

    pub fn add_point(&mut self, p: T) {
        if p < self.left {
            self.left = p;
        }
        if p > self.right {
            self.right = p;
        }
    }

    pub fn contains(&self, r: T) -> bool {
        r >= self.left && r <= self.right
    }
}

impl IntervalT<usize> {
    pub fn length(&self) -> usize {
        if self.is_empty() { 0 } else { self.right - self.left }
    }

    /// `operator-=`.  Upstream computes this in unsigned arithmetic, so an
    /// empty interval stays a wrapped-around pair instead of trapping.
    pub fn translate_back(&mut self, r: usize) {
        self.left = self.left.wrapping_sub(r);
        self.right = self.right.wrapping_sub(r);
    }

    /// The pair `(left . right)`, as `ly:grob-spanned-column-rank-interval`
    /// returns it.
    pub fn to_value(self) -> Value {
        Value::cons(vsize_to_scm(self.left), vsize_to_scm(self.right))
    }
}

impl IntervalT<i32> {
    pub fn length(&self) -> i32 {
        if self.is_empty() { 0 } else { self.right - self.left }
    }
}

impl IntervalT<Moment> {
    pub fn length(&self) -> Moment {
        if self.is_empty() { Moment::ZERO } else { self.right - self.left }
    }
}

/// `to_scm (vsize)`: an exact integer, a bignum beyond the fixnum range
/// (as `VPOS` is).
pub fn vsize_to_scm(n: usize) -> Value {
    match i64::try_from(n) {
        Ok(i) => Value::int(i),
        Err(_) => lilytub_scheme::number::parse(&n.to_string(), 10).expect("integer"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{LEFT, RIGHT};

    #[test]
    fn rank_intervals() {
        let mut iv = RankInterval::empty();
        assert!(iv.is_empty());
        assert_eq!((iv.left, iv.right), (usize::MAX, 0));
        assert_eq!(iv.length(), 0);
        iv.add_point(4);
        iv.add_point(2);
        assert_eq!((iv.at(LEFT), iv.at(RIGHT)), (2, 4));
        assert_eq!(iv.length(), 2);
        assert!(iv.contains(3) && !iv.contains(5));
        let mut full = RankInterval::empty();
        full.set_full();
        assert!(full.contains(0) && full.contains(usize::MAX));
        full.intersect(iv);
        assert_eq!(full, iv);
        iv.translate_back(2);
        assert_eq!(iv, RankInterval::new(0, 2));
        let mut wrapped = RankInterval::empty();
        wrapped.translate_back(1);
        assert_eq!((wrapped.left, wrapped.right), (usize::MAX - 1, usize::MAX));
    }
}
