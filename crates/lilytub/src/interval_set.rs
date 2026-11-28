//! A union of intervals on the real line (flower/interval-set.cc,
//! flower/include/interval-set.hh).

use crate::cxx_sort;
use crate::geometry::{Direction, Interval, LEFT, RIGHT};

/// `Interval_set`: disjoint intervals in ascending order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IntervalSet {
    intervals: Vec<Interval>,
}

impl IntervalSet {
    pub fn new() -> IntervalSet {
        IntervalSet { intervals: Vec::new() }
    }

    /// `Interval_set::interval_union`.
    pub fn interval_union(mut ivs: Vec<Interval>) -> IntervalSet {
        // `Interval::left_less`
        cxx_sort::sort_by_less(&mut ivs, |a, b| a.left < b.left);

        let mut ret = IntervalSet::new();
        let Some(first) = ivs.first() else { return ret };

        // The first interval is added even if it is empty, as upstream.
        ret.intervals.push(*first);

        // Go over the intervals from left to right.  An interval that
        // overlaps the last one is merged with it, any other one appended.
        for iv in &ivs[1..] {
            let last = ret.intervals.last_mut().expect("the set has an interval");
            if last.right >= iv.left {
                // std::max: the first argument unless it is less.
                if last.right < iv.right {
                    last.right = iv.right;
                }
            } else if !iv.is_empty() {
                ret.intervals.push(*iv);
            }
        }
        ret
    }

    pub fn intervals(&self) -> &[Interval] {
        &self.intervals
    }

    /// `Interval_set::upper_bound`: the index of the first interval whose
    /// left end is greater than `x` (`intervals ().len ()` if there is none).
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    pub fn upper_bound(&self, x: f64) -> usize {
        // Negated, not reversed: a NaN must behave as in std::upper_bound.
        self.intervals.partition_point(|iv| !(x < iv.left))
    }

    /// `Interval_set::nearest_point`: the point of the set that is closest
    /// to `x` in direction `d` (in either direction for the centre).
    pub fn nearest_point(&self, x: f64, d: Direction) -> f64 {
        let mut left = f64::NEG_INFINITY;
        let mut right = f64::INFINITY;

        let i = self.upper_bound(x);
        if i != self.intervals.len() {
            right = self.intervals[i].left;
        }

        if i != 0 {
            let left_iv = self.intervals[i - 1];
            // Its left end is not greater than x; if its right end is not
            // less than x, it contains x.
            if left_iv.right >= x {
                return x;
            }
            left = left_iv.right;
        }

        if d == RIGHT {
            return right;
        }
        if d == LEFT {
            return left;
        }
        if (right - x) < (x - left) { right } else { left }
    }

    /// `Interval_set::complement`.
    pub fn complement(&self) -> IntervalSet {
        let mut ret = IntervalSet::new();

        let (Some(first), Some(last)) = (self.intervals.first(), self.intervals.last()) else {
            ret.intervals.push(Interval::new(f64::NEG_INFINITY, f64::INFINITY));
            return ret;
        };

        if first.left > f64::NEG_INFINITY {
            ret.intervals.push(Interval::new(f64::NEG_INFINITY, first.left));
        }

        for pair in self.intervals.windows(2) {
            ret.intervals.push(Interval::new(pair[0].right, pair[1].left));
        }

        if last.right < f64::INFINITY {
            ret.intervals.push(Interval::new(last.right, f64::INFINITY));
        }
        ret
    }
}

#[cfg(test)]
mod tests {
    //! The cases of flower/test-interval-set.cc.

    use super::*;
    use crate::geometry::{CENTER, DOWN, UP};

    const INF: f64 = f64::INFINITY;

    #[test]
    fn interval_set_union() {
        // Overlapping intervals.
        let mut ivs = vec![Interval::new(-1.0, 1.0), Interval::new(0.0, 3.0), Interval::new(1.0, 2.0)];
        let result = IntervalSet::interval_union(ivs.clone());
        assert_eq!(result.intervals(), &[Interval::new(-1.0, 3.0)]);

        // Non-overlapping intervals.
        ivs.push(Interval::new(-5.0, -4.0));
        let result = IntervalSet::interval_union(ivs.clone());
        assert_eq!(result.intervals(), &[Interval::new(-5.0, -4.0), Interval::new(-1.0, 3.0)]);

        // Infinite intervals.
        ivs.push(Interval::new(-INF, -4.0));
        let result = IntervalSet::interval_union(ivs.clone());
        assert_eq!(result.intervals(), &[Interval::new(-INF, -4.0), Interval::new(-1.0, 3.0)]);

        // Empty intervals.
        ivs.push(Interval::new(INF, -INF));
        let result = IntervalSet::interval_union(ivs);
        assert_eq!(result.intervals().len(), 2);
    }

    #[test]
    fn interval_set_nearest_point() {
        let set = IntervalSet::interval_union(vec![Interval::new(-3.0, -1.0), Interval::new(1.0, 3.0)]);

        // If the point is in the set, direction does not matter.
        assert_eq!(set.nearest_point(-2.0, UP), -2.0);
        assert_eq!(set.nearest_point(-2.0, DOWN), -2.0);
        assert_eq!(set.nearest_point(-2.0, CENTER), -2.0);

        // If the point is not in the set, direction does matter.
        assert_eq!(set.nearest_point(-0.5, UP), 1.0);
        assert_eq!(set.nearest_point(-0.5, DOWN), -1.0);
        assert_eq!(set.nearest_point(-0.5, CENTER), -1.0);
        assert_eq!(set.nearest_point(0.5, CENTER), 1.0);

        // The return value can be +- infinity.
        assert_eq!(set.nearest_point(5.0, UP), INF);
        assert_eq!(set.nearest_point(5.0, DOWN), 3.0);
        assert_eq!(set.nearest_point(-5.0, DOWN), -INF);
        assert_eq!(set.nearest_point(-5.0, UP), -3.0);
    }

    #[test]
    fn interval_set_complement() {
        let mut ivs = vec![Interval::new(-3.0, -1.0), Interval::new(1.0, 3.0)];
        let set = IntervalSet::interval_union(ivs.clone()).complement();
        assert_eq!(set.intervals(), &[Interval::new(-INF, -3.0), Interval::new(-1.0, 1.0), Interval::new(3.0, INF)]);

        // Half-infinite sets are handled correctly.
        ivs.push(Interval::new(-INF, -2.0));
        let set = IntervalSet::interval_union(ivs).complement();
        assert_eq!(set.intervals(), &[Interval::new(-1.0, 1.0), Interval::new(3.0, INF)]);

        // Full and empty sets are handled correctly.
        let set = IntervalSet::new().complement();
        assert_eq!(set.intervals(), &[Interval::new(-INF, INF)]);
        let set = set.complement();
        assert_eq!(set.intervals().len(), 0);
    }
}
