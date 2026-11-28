//! Port of lily/dot-configuration.cc (lily/include/dot-configuration.hh):
//! an assignment of the dots of a dot column to staff positions.

use std::collections::BTreeMap;

use lilypot_scheme::R;

use crate::layout::dot_formatting_problem::DotFormattingProblem;
use crate::layout::prelude::*;
use crate::layout::staff_symbol_referencer;
use crate::layout::staff_symbol_referencer::null_dereference;

/// `Dot_position`.
#[derive(Clone, Copy)]
pub struct DotPosition {
    pub pos: i32,
    pub dir: Direction,
    pub dot: Option<&'static Grob>,
    pub dot_extents: Box,
    pub x_extent: Interval,
}

impl Default for DotPosition {
    /// `Dot_position::Dot_position`.
    fn default() -> DotPosition {
        DotPosition { pos: 0, dir: CENTER, dot: None, dot_extents: Box::default(), x_extent: Interval::EMPTY }
    }
}

/// `Dot_configuration`: the dots by staff position (upstream derives from
/// `std::map<int, Dot_position>`).
pub struct DotConfiguration<'a> {
    map: BTreeMap<i32, DotPosition>,
    pub problem: &'a DotFormattingProblem,
}

impl<'a> DotConfiguration<'a> {
    /// `Dot_configuration::Dot_configuration`.
    pub fn new(problem: &'a DotFormattingProblem) -> DotConfiguration<'a> {
        DotConfiguration { map: BTreeMap::new(), problem }
    }

    /// `map::begin` … `map::end`: the entries in ascending order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&i32, &DotPosition)> {
        self.map.iter()
    }

    /// `operator[]` as upstream uses it: assignment.
    pub fn set(&mut self, p: i32, dp: DotPosition) {
        self.map.insert(p, dp);
    }

    /// `Dot_configuration::badness`.
    pub fn badness(&self) -> i32 {
        let mut t = 0;
        for (&p, ent) in &self.map {
            let mut demerit = (p - ent.pos) * (p - ent.pos) * 2;
            let dot_move_dir = Direction((p - ent.pos).signum());
            if ent.dir != CENTER && dot_move_dir != ent.dir {
                demerit += 2;
            } else if dot_move_dir != UP {
                demerit += 1;
            }

            t += demerit;
        }

        t
    }

    /// `Dot_configuration::print`.
    pub fn print(&self) {
        print!("dotconf {{ ");
        for p in self.map.keys() {
            print!("{p}, ");
        }
        println!("}}");
    }

    /// `Dot_configuration::shifted`: shifts `k` and the following
    /// (preceding) entries up (down) as necessary to prevent staff line
    /// collisions if `d` is up (down).  If `k` is not in the configuration,
    /// nothing moves.
    pub fn shifted(&self, k: i32, d: Direction) -> R<DotConfiguration<'a>> {
        let mut new_cfg = DotConfiguration::new(self.problem);
        let mut offset = 0;

        let mut process_entry = |p: i32, ent: &DotPosition| -> R<()> {
            let mut p = p;
            if p == k {
                let Some(dot) = ent.dot else {
                    return null_dereference("Dot_configuration::shifted", "a dot position without a dot");
                };
                if staff_symbol_referencer::on_line(dot, p)? {
                    p += d.0;
                } else {
                    p += 2 * d.0;
                }

                offset = 2 * d.0;

                new_cfg.map.insert(p, *ent);
            } else {
                if !new_cfg.map.contains_key(&p) {
                    offset = 0;
                }
                new_cfg.map.insert(p + offset, *ent);
            }
            Ok(())
        };

        if d > CENTER {
            for (&p, ent) in &self.map {
                process_entry(p, ent)?;
            }
        } else {
            for (&p, ent) in self.map.iter().rev() {
                process_entry(p, ent)?;
            }
        }

        Ok(new_cfg)
    }

    /// `Dot_configuration::remove_collision`: removes the collision at
    /// `p` by shifting up or down, whichever is best.
    pub fn remove_collision(&mut self, p: i32) -> R<()> {
        let collide = self.map.contains_key(&p);

        if collide {
            let cfg_up = self.shifted(p, UP)?;
            let cfg_down = self.shifted(p, DOWN)?;

            let b_up = cfg_up.badness();
            let b_down = cfg_down.badness();

            self.map = if b_up < b_down { cfg_up.map } else { cfg_down.map };
        }
        Ok(())
    }

    /// `Dot_configuration::x_offset`.
    pub fn x_offset(&self) -> f64 {
        let mut off = 0.0;
        for &p in self.map.keys() {
            let height = self.problem.head_skyline().height(f64::from(p));
            // `std::max (off, height)`.
            if off < height {
                off = height;
            }
        }
        off
    }
}
