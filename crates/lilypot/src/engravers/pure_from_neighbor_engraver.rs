//! lily/pure-from-neighbor-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::cxx_sort;
use crate::engraver::{GrobInfo, lookup_acknowledger};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Item, pointer_group_interface};
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct PureFromNeighborEngraver {
    pure_relevants: RefCell<Vec<Item>>,
    need_pure_heights_from_neighbors: RefCell<Vec<Item>>,
}

fn in_same_column(g1: Item, g2: Item) -> bool {
    let r1 = g1.spanned_column_rank_interval();
    let r2 = g2.spanned_column_rank_interval();
    r1.at(LEFT) == r2.at(LEFT) && r1.at(RIGHT) == r2.at(RIGHT) && r1.at(LEFT) == r1.at(RIGHT)
}

impl PureFromNeighborEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PureFromNeighborEngraver {
            pure_relevants: RefCell::new(Vec::new()),
            need_pure_heights_from_neighbors: RefCell::new(Vec::new()),
        }))
    }

    fn acknowledge_item(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let item = info.item_arg()?;
        if item.internal_has_interface(sym!("pure-from-neighbor-interface")) {
            self.need_pure_heights_from_neighbors.borrow_mut().push(item);
        } else {
            self.pure_relevants.borrow_mut().push(item);
        }
        Ok(())
    }
}

impl TranslatorImpl for PureFromNeighborEngraver {
    fn class_name(&self) -> &'static str {
        "Pure_from_neighbor_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(PureFromNeighborEngraver, "Pure_from_neighbor_engraver";
            "item" => acknowledge_item,
        );
        lookup_acknowledger(table, sym)
    }

    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        let mut need = std::mem::take(&mut *self.need_pure_heights_from_neighbors.borrow_mut());
        if need.is_empty() {
            return Ok(());
        }
        let mut pure_relevants = std::mem::take(&mut *self.pure_relevants.borrow_mut());

        let left_rank = |item: &Item| item.spanned_column_rank_interval().at(LEFT);
        // `Grob::less`
        let less = |a: &Item, b: &Item| left_rank(a) < left_rank(b);
        cxx_sort::sort_by_less(&mut need, less);
        cxx_sort::sort_by_less(&mut pure_relevants, less);

        // first, clump need_pure_heights_from_neighbors into vectors of
        // grobs that have the same column.
        let mut l = 0;
        let mut clumps: Vec<Vec<Item>> = Vec::new();
        loop {
            let mut temp = vec![need[l]];
            while l < need.len() - 1 && left_rank(&need[l]) == left_rank(&need[l + 1]) {
                temp.push(need[l + 1]);
                l += 1;
            }
            clumps.push(temp);
            l += 1;
            if l >= need.len() {
                break;
            }
        }

        // then, loop through the pure_relevants_ list, adding the items to
        // the elements of need_pure_heights_from_neighbors_ on either side.
        let mut pos: [Option<usize>; 2] = [None, Some(0)];
        for pure_relevant in &pure_relevants {
            while let Some(p1) = pos[1]
                && p1 < clumps.len()
                && left_rank(pure_relevant) > left_rank(&clumps[p1][0])
            {
                pos[0] = pos[1];
                pos[1] = Some(p1 + 1);
            }
            for p in pos.into_iter().flatten() {
                if p < clumps.len() {
                    for needy in &clumps[p] {
                        if !in_same_column(*needy, *pure_relevant) {
                            pointer_group_interface::add_grob(needy.grob(), sym!("neighbors"), pure_relevant.grob())?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Pure_from_neighbor_engraver", Value::NIL, PureFromNeighborEngraver::create);
}
