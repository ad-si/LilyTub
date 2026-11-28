//! Rods: minimum distances between two items, which end up as minimum
//! distances between their columns (lily/rod.cc, lily/include/rod.hh).

use lilytub_scheme::R;

use crate::layout::prelude::*;
use crate::layout::spaceable_grob;
use crate::misc::contract;

#[derive(Clone, Copy, Debug)]
pub struct Rod {
    pub item_drul: Drul<Option<Item>>,
    pub distance: f64,
}

impl Default for Rod {
    fn default() -> Rod {
        Rod::new()
    }
}

impl Rod {
    pub fn new() -> Rod {
        Rod { item_drul: Drul::new(None, None), distance: 0.0 }
    }

    /// Turns the rod into one between the columns of its items and adds it
    /// to the left column.  The rod keeps the columns and the distance
    /// between them, which callers that reuse the rod rely on.
    pub fn add_to_cols(&mut self) -> R<()> {
        let (Some(left), Some(right)) = (self.item_drul[LEFT], self.item_drul[RIGHT]) else { return Ok(()) };

        let mut cols: Drul<Option<PaperColumn>> = Drul::new(None, None);
        for (d, item) in [(LEFT, left), (RIGHT, right)] {
            let pc = item.get_column();
            self.distance = contract((-d).sign(), item.relative_coordinate(pc.map(PaperColumn::grob), Axis::X)?, self.distance);
            self.item_drul[d] = pc.map(PaperColumn::item);
            cols[d] = pc;
        }

        if let (Some(left), Some(right)) = (cols[LEFT], cols[RIGHT])
            && left != right
        {
            spaceable_grob::add_rod(left, right, self.distance)?;
        }
        Ok(())
    }

    /// The distance by which the bounds protrude into the rod.
    pub fn bounds_protrusion(&self) -> R<f64> {
        let mut w = 0.0;
        for d in [LEFT, RIGHT] {
            if let Some(item) = self.item_drul[d] {
                w = contract((-d).sign(), item.extent(Some(item.grob()), Axis::X)?.at(-d), w);
            }
        }
        Ok(w)
    }
}
