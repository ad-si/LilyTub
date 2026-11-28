//! Items: grobs of fixed width that live in one column
//! (lily/item.cc, lily/item-scheme.cc).

use std::cell::Cell;
use std::ops::Deref;

use lilypot_scheme::value::Vector;
use lilypot_scheme::{R, Value, error, prim, sym};

use crate::geometry::{CENTER, Direction, Interval, LEFT, RIGHT};
use crate::moment::Moment;
use crate::scm::{to_bool, type_error};

use super::{ClassData, Grob, IntervalT, PaperColumn, RankInterval, System};

/// The members `Item` adds to `Grob`.
pub(super) struct ItemData {
    /// The copies made for the end and for the start of a line.
    broken_to_drul: [Cell<Option<Item>>; 2],
    cached_pure_height_valid: Cell<bool>,
    cached_pure_height: Cell<Interval>,
}

impl ItemData {
    pub(super) fn new() -> ItemData {
        ItemData {
            broken_to_drul: [Cell::new(None), Cell::new(None)],
            cached_pure_height_valid: Cell::new(false),
            cached_pure_height: Cell::new(Interval::EMPTY),
        }
    }
}

fn drul_index(d: Direction) -> usize {
    if d.0 < 0 { 0 } else { 1 }
}

/// A grob of class `Item` or `Paper_column` (upstream's `Item *`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Item(pub(super) &'static Grob);

impl Deref for Item {
    type Target = Grob;
    fn deref(&self) -> &Grob {
        self.0
    }
}

/// `Item::get_system`: the system of the X parent.
pub(super) fn get_system(me: &Grob) -> R<Option<System>> {
    match me.get_x_parent() {
        Some(g) => g.get_system(),
        None => Ok(None),
    }
}

impl Item {
    /// `Item::Item (SCM)`: a new item with the given immutable properties.
    pub fn new(props: Value) -> R<Item> {
        let grob = Grob::construct(props, ClassData::Item(ItemData::new()))?;
        grob.add_interface(sym!("item-interface"));
        Ok(Item(grob))
    }

    /// `Item::Item (Item const &)`.  Nothing of the item's own is copied:
    /// the clone is neither broken nor has it a cached height.
    pub(super) fn new_copy(src: &Grob) -> Item {
        Item(Grob::construct_copy(src, ClassData::Item(ItemData::new())))
    }

    /// `unsmob<Item>`.
    pub fn unsmob(v: Value) -> Option<Item> {
        Grob::unsmob(v).and_then(Grob::as_item)
    }

    pub fn grob(self) -> &'static Grob {
        self.0
    }

    fn data(&self) -> &'static ItemData {
        self.0.item_data().expect("item")
    }

    /// `clone ()`.
    pub fn clone_item(self) -> Item {
        self.0.clone_grob().as_item().expect("item")
    }

    pub fn original(self) -> Option<Item> {
        // An item is only ever cloned from an item.
        self.0.original().and_then(Grob::as_item)
    }

    /// Whether `me` belongs to a non-musical column: the `non-musical`
    /// property of its outermost item ancestor.
    pub fn is_non_musical(me: &Grob) -> R<bool> {
        match me.get_x_parent().and_then(Grob::as_item) {
            Some(i) => Item::is_non_musical(i.grob()),
            None => Ok(to_bool(me.get_property(sym!("non-musical"))?)),
        }
    }

    /// Virtual `get_column ()`: the paper column this item is in.
    pub fn get_column(self) -> Option<PaperColumn> {
        if let Some(column) = self.0.as_paper_column() {
            return Some(column);
        }
        self.0.get_x_parent().and_then(Grob::as_item).and_then(Item::get_column)
    }

    /// Makes the copies for the end and for the start of a line, if this
    /// item is in a non-musical column.
    pub fn break_breakable_item(self, sys: System) -> R<()> {
        if self.is_broken() {
            self.programming_error("item is already broken");
            return Ok(());
        }

        if self.original().is_some() {
            self.programming_error("item is a clone; refusing to break");
            return Ok(());
        }

        if Item::is_non_musical(self.0)? {
            let mut new_copies = [None, None];
            for d in [LEFT, RIGHT] {
                let item = self.clone_item();
                sys.typeset_grob(item.grob())?;
                new_copies[drul_index(d)] = Some(item);
            }
            let data = self.data();
            data.broken_to_drul[0].set(new_copies[0]);
            data.broken_to_drul[1].set(new_copies[1]);
        }
        Ok(())
    }

    pub fn is_broken(self) -> bool {
        let data = self.data();
        data.broken_to_drul[0].get().is_some() || data.broken_to_drul[1].get().is_some()
    }

    /// This item, or its copy, that is on system `l`.
    pub fn find_broken_piece(self, l: System) -> R<Option<Item>> {
        if self.0.get_system()? == Some(l) {
            return Ok(Some(self));
        }

        for d in [LEFT, RIGHT] {
            if let Some(s) = self.data().broken_to_drul[drul_index(d)].get()
                && s.get_system()? == Some(l)
            {
                return Ok(Some(s));
            }
        }

        Ok(None)
    }

    /// `LEFT` for the copy at the end of a line, `RIGHT` for the one at
    /// the start, and `CENTER` for an original.
    pub fn break_status_dir(self) -> Direction {
        match self.original() {
            Some(i) => {
                if i.data().broken_to_drul[0].get() == Some(self) {
                    LEFT
                } else {
                    RIGHT
                }
            }
            None => CENTER,
        }
    }

    /// Whether `break-visibility` lets this item be seen at its place in the line.
    pub fn break_visible(self) -> R<bool> {
        let vis = self.get_property(sym!("break-visibility"))?;
        if let Some(vector) = vis.get::<Vector>() {
            let index = (self.break_status_dir().0 + 1) as usize;
            if index >= vector.len() {
                return error::out_of_range("vector-ref", 2, Value::int(index as i64));
            }
            return Ok(to_bool(vector.get(index)));
        }
        Ok(true)
    }

    /// The item itself for `CENTER`, else its copy for that side of a break.
    pub fn find_prebroken_piece(self, d: Direction) -> Option<Item> {
        if d == CENTER { Some(self) } else { self.data().broken_to_drul[drul_index(d)].get() }
    }

    pub fn pure_find_visible_prebroken_piece(self, start: usize, end: usize) -> R<Option<Item>> {
        let mut it = Some(self);

        // An item killed before its parents were set has no column.
        let Some(col) = self.get_column() else { return Ok(None) };

        let rank = col.get_rank();
        if rank == start {
            it = self.find_prebroken_piece(RIGHT);
        } else if rank == end {
            it = self.find_prebroken_piece(LEFT);
        }

        let Some(it) = it else {
            return super::null_dereference("Item::pure_find_visible_prebroken_piece", "an item at a line end that is not broken");
        };
        Ok(if it.break_visible()? { Some(it) } else { None })
    }

    pub fn spanned_column_rank_interval(self) -> RankInterval {
        // An item killed before its parents were set has no column.
        match self.get_column() {
            Some(col) => RankInterval::new(col.get_rank(), col.get_rank()),
            None => RankInterval::empty(),
        }
    }

    pub fn spanned_system_rank_interval(self) -> R<RankInterval> {
        if let Some(st) = self.0.get_system()? {
            return Ok(RankInterval::new(st.get_rank(), st.get_rank()));
        }

        let mut sr = RankInterval::empty();
        for d in [LEFT, RIGHT] {
            if let Some(bi) = self.find_prebroken_piece(d)
                && bi.get_system()?.is_some()
                && let Some(system) = bi.get_system()?
            {
                sr.add_point(system.get_rank());
            }
        }

        Ok(sr)
    }

    /// The pure height, computed once: an item's pure height is assumed
    /// not to depend on `start` and `end`.
    pub fn pure_y_extent(self, g: Option<&Grob>, start: usize, end: usize) -> R<Interval> {
        let data = self.data();
        if data.cached_pure_height_valid.get() {
            return Ok(data.cached_pure_height.get() + self.pure_relative_y_coordinate(g, start, end)?);
        }

        self.cache_pure_height(self.grob_pure_y_extent(Some(self.0), start, end)?);
        Ok(data.cached_pure_height.get() + self.pure_relative_y_coordinate(g, start, end)?)
    }

    pub fn cache_pure_height(self, height: Interval) {
        let data = self.data();
        data.cached_pure_height.set(height);
        data.cached_pure_height_valid.set(true);
    }
}

/// The time between the columns of two items.  A missing end takes the
/// time of the other one.
pub fn spanned_time_interval(l: Option<Item>, r: Option<Item>) -> R<IntervalT<Moment>> {
    let bounds = [l, r];
    let mut iv: IntervalT<Moment> = IntervalT::empty();

    for d in [LEFT, RIGHT] {
        if let Some(column) = bounds[drul_index(d)].and_then(Item::get_column) {
            *iv.at_mut(d) = Moment::from_value(column.get_property(sym!("when"))?, iv.at(d));
        }
    }

    for d in [LEFT, RIGHT] {
        if bounds[drul_index(d)].and_then(Item::get_column).is_none() {
            *iv.at_mut(d) = iv.at(-d);
        }
    }

    Ok(iv)
}

pub(super) fn item_arg(subr: &str, pos: usize, v: Value) -> R<Item> {
    match Item::unsmob(v) {
        Some(item) => Ok(item),
        None => type_error(subr, pos, v, "Item"),
    }
}

pub(crate) fn init() {
    prim!("ly:item?", 1, 0, false, |a| Ok(Value::bool(Item::unsmob(a[0]).is_some())));
    prim!("ly:item-break-dir", 1, 0, false, |a| Ok(item_arg("ly_item_break_dir", 1, a[0])?.break_status_dir().to_value()));
    prim!("ly:item-get-column", 1, 0, false, |a| {
        let me = item_arg("ly_item_get_column", 1, a[0])?;
        Ok(match me.get_column() {
            Some(col) => col.self_scm(),
            None => Value::NIL,
        })
    });
}
