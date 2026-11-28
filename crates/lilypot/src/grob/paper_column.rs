//! Paper columns: the top-most X parents of items, positioned by the
//! spacing engine (lily/paper-column.cc).

use std::cell::Cell;
use std::ops::Deref;

use lilypot_scheme::{R, Value, error, prim, sym};

use crate::geometry::{Axis, DOWN, Direction, Interval, LEFT, Offset, UP};
use crate::moment::Moment;
use crate::rational::Rational;
use crate::scm::{assert_smob, is_rational, to_bool, to_rational};
use crate::spring::Spring;
use crate::stencil::{filled_box, points_to_line_stencil};

use super::item::ItemData;
use super::{ClassData, Grob, Item, Spanner, System, VPOS, extract_grob_set, missing, pointer_group_interface, robust_relative_extent};

/// The members `Paper_column` adds to `Item`.
pub(super) struct PaperColumnData {
    /// Columns are numbered as they are created, starting with 0 for the
    /// left-most.  They come in pairs: non-musical columns have even
    /// ranks, musical ones odd ranks.
    rank: Cell<usize>,
    /// The line this column is in, known after line breaking.
    pub(super) system: Cell<Option<System>>,
}

/// A grob of class `Paper_column` (upstream's `Paper_column *`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PaperColumn(pub(super) Item);

impl Deref for PaperColumn {
    type Target = Item;
    fn deref(&self) -> &Item {
        &self.0
    }
}

/// `Paper_column::internal_set_as_bound_of_spanner`.
pub(super) fn internal_set_as_bound_of_spanner(me: PaperColumn, s: Spanner, _d: Direction) -> R<bool> {
    let ok = s.accepts_as_bound_paper_column(me);
    if ok {
        // A column that bounds a spanner must stay alive, so that the
        // spanner has a meaningful position and can be broken.
        pointer_group_interface::add_grob(me.grob(), sym!("bounded-by-me"), s.grob())?;
    }
    Ok(ok)
}

impl PaperColumn {
    /// `Paper_column::Paper_column (SCM)`: a new column, not yet part of a system.
    pub fn new(props: Value) -> R<PaperColumn> {
        let data = PaperColumnData { rank: Cell::new(VPOS), system: Cell::new(None) };
        let grob = Grob::construct(props, ClassData::PaperColumn(ItemData::new(), data))?;
        grob.add_interface(sym!("item-interface"));
        grob.add_interface(sym!("paper-column-interface"));
        Ok(PaperColumn(Item(grob)))
    }

    /// `Paper_column::Paper_column (Paper_column const &)`: the copy keeps
    /// the rank, but is on no system.
    pub(super) fn new_copy(src: &Grob, src_data: &PaperColumnData) -> PaperColumn {
        let data = PaperColumnData { rank: Cell::new(src_data.rank.get()), system: Cell::new(None) };
        PaperColumn(Item(Grob::construct_copy(src, ClassData::PaperColumn(ItemData::new(), data))))
    }

    /// `unsmob<Paper_column>`.
    pub fn unsmob(v: Value) -> Option<PaperColumn> {
        Grob::unsmob(v).and_then(Grob::as_paper_column)
    }

    pub fn grob(self) -> &'static Grob {
        self.0.grob()
    }

    pub fn item(self) -> Item {
        self.0
    }

    fn data(&self) -> &'static PaperColumnData {
        self.grob().paper_column_data().expect("paper column")
    }

    /// `clone ()`.
    pub fn clone_paper_column(self) -> PaperColumn {
        self.grob().clone_grob().as_paper_column().expect("paper column")
    }

    pub fn original(self) -> Option<PaperColumn> {
        // A paper column is only ever cloned from a paper column.
        self.grob().original().and_then(Grob::as_paper_column)
    }

    /// A column is its own column.
    pub fn get_column(self) -> Option<PaperColumn> {
        Some(self)
    }

    /// The line this column is in, known after line breaking.  Unlike for
    /// other grobs this is a stored value, so it cannot fail.
    pub fn get_system(self) -> Option<System> {
        self.data().system.get()
    }

    pub fn set_system(self, s: Option<System>) {
        self.data().system.set(s);
    }

    /// The column itself for `CENTER`, else its copy for that side of a break.
    pub fn find_prebroken_piece(self, d: Direction) -> Option<PaperColumn> {
        // The pieces are clones of the original.
        self.0.find_prebroken_piece(d).and_then(|item| item.grob().as_paper_column())
    }

    /// Orders columns by rank.
    pub fn rank_less(a: PaperColumn, b: PaperColumn) -> bool {
        a.get_rank() < b.get_rank()
    }

    pub fn get_rank(self) -> usize {
        self.data().rank.get()
    }

    pub fn set_rank(self, rank: usize) {
        self.data().rank.set(rank);
    }

    /// Whether the column has musical content: a `shortest-starter-duration`.
    pub fn is_musical(me: &Grob) -> R<bool> {
        let st = me.get_property(sym!("shortest-starter-duration"))?;
        let duration = if is_rational(st) { to_rational(st) } else { Rational::ZERO };
        Ok(!duration.is_zero())
    }

    /// The `when` property, or zero.
    pub fn when_mom(me: &Grob) -> R<Moment> {
        let m = me.get_property(sym!("when"))?;
        Ok(m.downcast::<Moment>().copied().unwrap_or(Moment::ZERO))
    }

    /// Whether anything depends on this column.
    pub fn is_used(me: &Grob) -> R<bool> {
        let elts = extract_grob_set(Some(me), sym!("elements"))?;
        if !elts.is_empty() {
            return Ok(true);
        }

        let bbm = extract_grob_set(Some(me), sym!("bounded-by-me"))?;
        if !bbm.is_empty() {
            return Ok(true);
        }

        if PaperColumn::is_breakable(me)? {
            return Ok(true);
        }

        if to_bool(me.get_property(sym!("used"))?) {
            return Ok(true);
        }

        if me.get_property(sym!("labels"))?.is_pair() {
            return Ok(true);
        }

        Ok(false)
    }

    /// Whether a line may be broken at this column.
    pub fn is_breakable(me: &Grob) -> R<bool> {
        Ok(me.get_property(sym!("line-break-permission"))?.is_symbol())
    }

    /// The distance that keeps the skylines of two columns apart.
    pub fn minimum_distance(left: &Grob, right: &Grob) -> R<f64> {
        let left_skylines = left.get_property(sym!("horizontal-skylines"))?;
        let right_skylines = right.get_property(sym!("horizontal-skylines"))?;
        let distance = missing::skyline_minimum_distance(left, right, left_skylines, right_skylines)?;
        Ok(distance.max(0.0))
    }

    /// The horizontal extent of a break align group in this (non-musical)
    /// column, relative to the system; the point at which the column is
    /// if there is no such group, or if it is empty.  `align_syms` is a
    /// break align symbol or a list of them, tried in order;
    /// `break-alignment` stands for all break-aligned items together.
    pub fn break_align_width(me: &Grob, align_syms: Value) -> R<Interval> {
        let sys = me.get_x_parent();
        let coord = me.relative_coordinate(sys, Axis::X)?;

        let align_syms = if align_syms.is_symbol() { Value::list(&[align_syms]) } else { align_syms };

        if PaperColumn::is_musical(me)? {
            me.programming_error("tried to get break-align-width of a musical column");
            return Ok(Interval::new(coord, coord));
        }

        let Some(break_alignment) = Item::unsmob(me.get_object(sym!("break-alignment"))?) else {
            return Ok(Interval::new(coord, coord));
        };

        let mut align: Option<&'static Grob> = None;
        for align_sym in align_syms.iter() {
            if align_sym == sym!("break-alignment") {
                // If the whole alignment is empty, so are its groups; its
                // extent needs no check here.
                align = Some(break_alignment.grob());
                break;
            }
            if let Some(group) = missing::break_alignment_interface_find_nonempty_break_align_group(break_alignment, align_sym)? {
                align = Some(group);
                break;
            }
        }

        let Some(align) = align else { return Ok(Interval::new(coord, coord)) };

        let ext = align.extent(Some(me), Axis::X)?;
        if ext.is_empty() {
            return Ok(Interval::new(coord, coord));
        }

        Ok(ext + coord)
    }

    /// The combined extent of the elements of `column` that have the
    /// interface `iface`, each relative to itself.
    pub fn get_interface_extent(column: &Grob, iface: Value, a: Axis) -> R<Interval> {
        let mut extent = Interval::EMPTY;

        let elts = extract_grob_set(Some(column), sym!("elements"))?;

        for elt in elts {
            if elt.internal_has_interface(iface) {
                extent.unite(robust_relative_extent(elt, Some(elt), a)?);
            }
        }

        Ok(extent)
    }

    /// Whether this is a column whose note heads a ligature engraver
    /// moved to another column.  A workaround for those engravers.
    pub fn is_extraneous_column_from_ligature(me: &Grob) -> R<bool> {
        if !PaperColumn::is_musical(me)? {
            return Ok(false);
        }

        // The column is extraneous if all the note heads it lists as
        // elements belong to another column.
        let elts = extract_grob_set(Some(me), sym!("elements"))?;
        let mut has_notehead = false;
        for elt in elts {
            if elt.internal_has_interface(sym!("rhythmic-head-interface")) {
                has_notehead = true;
                let Some(item) = elt.as_item() else {
                    return super::null_dereference(
                        "Paper_column::is_extraneous_column_from_ligature",
                        "a rhythmic head that is not an item",
                    );
                };
                if item.get_column().map(PaperColumn::grob) == Some(me.me()) {
                    return Ok(false);
                }
            }
        }
        Ok(has_notehead)
    }
}

impl PaperColumn {
    /// `Paper_column::print`, the Scheme callback `ly:paper-column::print`:
    /// an optional stencil for debugging, which shows the rank of the
    /// column, its moment, the ideal distances to other columns as blue
    /// arrows and the minimum distances as red arrows.
    pub fn print(p: Value) -> R {
        // Upstream does not check the argument.
        let Some(me) = PaperColumn::unsmob(p) else {
            return super::null_dereference("Paper_column::print", "an argument that is not a paper column");
        };
        let me_grob = me.grob();

        let r = me.get_rank().to_string();

        let when = match me_grob.get_property(sym!("when"))?.downcast::<Moment>() {
            Some(mom) => mom.to_string(),
            None => "?/?".to_owned(),
        };

        let musfont = crate::layout::font_interface::get_default_font(me_grob)?.expect("font");
        let mut t = crate::font::text_interface::grob_interpret_markup(me_grob, Value::string(r))?;
        let when_mol = crate::font::text_interface::grob_interpret_markup(me_grob, Value::string(when))?;
        t.scale(1.2, 1.4);
        t.add_at_edge(Axis::Y, DOWN, &when_mol, 0.1)?;
        t.align_to(Axis::X, LEFT.sign())?;
        // Compensates for font serifs and half the letter distance.
        t.translate(Offset::new(-0.1, 0.0))?;
        t.align_to(Axis::Y, DOWN.sign())?;

        let mut l = filled_box(crate::geometry::Box::new(Interval::new(0.0, 0.02), Interval::new(-8.0, -1.0)));

        let small_pad = 0.15;
        let big_pad = 0.35;

        // The number of arrows printed by both loops.
        let mut j = 0;

        let mut s = me_grob.get_object(sym!("ideal-distances"))?;
        while let Some(cell) = s.as_pair() {
            s = cell.cdr();
            let sp = Spring::from_value(cell.car().car()?);
            match Grob::unsmob(cell.car().cdr()?) {
                Some(other) if other.get_system()?.is_some() => {}
                _ => continue,
            }

            j += 1;

            let mut arrowhead = musfont.find_by_name("arrowheads.open.01");
            // The initial scaling; it also scales with the font size.
            arrowhead.scale(1.0, 1.66);
            let head_len = arrowhead.extent(Axis::X).length();

            let Some(sp) = sp else {
                return super::null_dereference("Paper_column::print", "an ideal distance that is not a spring");
            };
            let number_markup = Value::string(format!("{:5.2}", sp.ideal_distance()));
            let mut number_stc = crate::font::text_interface::grob_interpret_markup(me_grob, number_markup)?;
            number_stc.scale(1.0, 1.1);
            let num_height = number_stc.extent(Axis::Y).length();
            let num_len = number_stc.extent(Axis::X).length();
            number_stc.align_to(Axis::Y, DOWN.sign())?;

            // The Y coordinate of the arrow relative to the top of `l`.
            let mut y = -2.5;
            y = crate::misc::contract_sub_mul(y, f64::from(j), num_height + small_pad + big_pad);
            // The number is centred on the arrow without its head.
            let num_off = Offset::new((sp.ideal_distance() - num_len - head_len) / 2.0, y + small_pad);

            let p2 = Offset::new(sp.ideal_distance(), y);
            let pts = [Offset::new(0.0, y), p2];

            let mut id_stencil = points_to_line_stencil(0.1, &pts);
            id_stencil.add_stencil(&arrowhead.translated(p2)?);
            id_stencil.add_stencil(&number_stc.translated(num_off)?);
            // A lighter shade of blue stays legible on a black background.
            id_stencil = id_stencil.in_color(rgba(0.2, 0.4, 1.0))?;
            l.add_stencil(&id_stencil);
        }

        let mut s = me_grob.get_object(sym!("minimum-distances"))?;
        while let Some(cell) = s.as_pair() {
            s = cell.cdr();
            let dist_scm = cell.car().cdr()?;
            let dist = match lilypot_scheme::number::to_f64(dist_scm) {
                Some(dist) => dist,
                // `scm_to_double`.
                None => {
                    return error::scm_error(
                        sym!("wrong-type-arg"),
                        "",
                        "Wrong type (expecting ~A): ~S",
                        Value::list(&[Value::str("real number"), dist_scm]),
                        Value::list(&[dist_scm]),
                    );
                }
            };
            match Grob::unsmob(cell.car().car()?) {
                Some(other) if other.get_system()? == me.get_system() => {}
                _ => continue,
            }

            j += 1;

            let mut arrowhead = musfont.find_by_name("arrowheads.open.01");
            // The initial scaling; it also scales with the font size.
            arrowhead.scale(1.0, 1.66);
            let head_len = arrowhead.extent(Axis::X).length();

            let number_markup = Value::string(format!("{dist:5.2}"));
            let mut number_stc = crate::font::text_interface::grob_interpret_markup(me_grob, number_markup)?;
            number_stc.scale(1.0, 1.1);
            let num_height = number_stc.extent(Axis::Y).length();
            let num_len = number_stc.extent(Axis::X).length();
            number_stc.align_to(Axis::Y, UP.sign())?;

            // The Y coordinate of the arrow relative to the top of `l`.
            let mut y = -3.0;
            y = crate::misc::contract_sub_mul(y, f64::from(j), num_height + small_pad + big_pad);
            // The number is centred on the arrow without its head.
            let num_off = Offset::new((dist - num_len - head_len) / 2.0, y - small_pad);

            let p2 = Offset::new(dist, y);
            let pts = [Offset::new(0.0, y), p2];

            let mut id_stencil = points_to_line_stencil(0.1, &pts);
            id_stencil.add_stencil(&arrowhead.translated(p2)?);
            id_stencil.add_stencil(&number_stc.translated(num_off)?);
            // A lighter shade of red stays legible on a black background.
            id_stencil = id_stencil.in_color(rgba(1.0, 0.25, 0.25))?;
            l.add_stencil(&id_stencil);
        }
        t.add_stencil(&l);
        Ok(t.to_value())
    }
}

/// The colour list `Stencil::in_color (r, g, b)` builds.
fn rgba(r: f64, g: f64, b: f64) -> Value {
    Value::list(&[Value::real(r), Value::real(g), Value::real(b), Value::real(1.0)])
}

pub(crate) fn init() {
    prim!("ly:paper-column::print", 1, 0, false, |a| PaperColumn::print(a[0]));
    prim!("ly:paper-column::break-align-width", 2, 0, false, |a| {
        const SUBR: &str = "ly_paper_column__break_align_width";
        let me = assert_smob::<Grob>(SUBR, 1, a[0], "Grob")?;
        if !(a[1].is_symbol() || a[1].is_list()) {
            // Upstream reports the name of the C++ function here.
            return error::wrong_type_expecting(SUBR, 2, "symbol or list", a[1]);
        }
        Ok(PaperColumn::break_align_width(me, a[1])?.to_value())
    });
}
