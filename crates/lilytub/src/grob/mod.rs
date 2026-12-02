//! Graphical objects ("grobs"): the objects engravers create and the
//! layout code positions and prints (lily/grob.cc and the files named in
//! the submodules).
//!
//! Upstream has a class hierarchy `Grob` > `Item` > `Paper_column` and
//! `Grob` > `Spanner` > `System`.  Here one type, [`Grob`], is the Scheme
//! object, and carries the data of its class in an enum.  The handles
//! [`Item`], [`Spanner`], [`PaperColumn`] and [`System`] are statically
//! typed views of a grob in the role of upstream's `Item *` etc.; each
//! dereferences to its base class, down to `Grob`.
//!
//! | upstream                          | here                              |
//! |-----------------------------------|-----------------------------------|
//! | `Grob *`                          | `&'static Grob`                   |
//! | `Item *`, `Spanner *`, ...        | `Item`, `Spanner`, ...            |
//! | `unsmob<Grob> (s)`                | `Grob::unsmob (s)`                |
//! | `unsmob<Item> (s)`                | `Item::unsmob (s)`                |
//! | `dynamic_cast<Item *> (g)`        | `g.as_item ()`                    |
//! | `get_property (g, "foo")`         | `g.get_property (sym! ("foo"))?`  |
//! | `has_interface<Align_interface> (g)` | `has_interface (g, sym! ("align-interface"))` |
//! | virtual member functions          | methods of `Grob` that dispatch on the class |
//!
//! Whatever can run a property callback can throw, and returns `R<_>`.

use std::cell::Cell;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use lilytub_scheme::{Object, R, Value, apply, error, number, prim, sym};

use crate::general::assq;
use crate::geometry::{Axis, Direction, Interval, LEFT, Offset, RIGHT, is_number_pair};
use crate::input::Input;
use crate::lily;
use crate::output_def::OutputDef;
use crate::prob::{Prob, as_stream_event};
use crate::scm::{assert_smob, to_bool, to_real, type_error};
use crate::stencil::{Stencil, as_stencil, points_to_line_stencil};
use crate::unpure_pure::UnpurePureContainer;
use crate::warn;

mod break_substitution;
mod closure;
mod grob_array;
mod interval_t;
mod item;
pub mod missing;
mod paper_column;
pub mod pointer_group_interface;
mod property;
mod scheme;
mod spanner;
mod system;
#[cfg(test)]
mod tests;

pub use closure::{add_offset_callback, axis_offset_symbol, axis_parent_positioning, chain_callback, chain_offset_callback};
pub use grob_array::{GrobArray, GrobSet, grob_array_to_list, grob_list_to_grob_array, ly_scm2link_array};
pub use interval_t::{IntervalBound, IntervalT, RankInterval, Slice, vsize_to_scm};
pub use item::{Item, spanned_time_interval};
pub use paper_column::PaperColumn;
pub use pointer_group_interface::{extract_grob_set, extract_item_set, extract_spanner_set};
pub use property::{call_pure_function, check_debug_callback, scm_to_vsize, set_nested_property};
pub use spanner::{Spanner, add_bound_item};
pub use system::{ColumnXPositions, System, get_root_system, grob_2d_less};

use item::ItemData;
use paper_column::PaperColumnData;
use spanner::SpannerData;
use system::SystemData;

/// `VPOS`: the rank of a column that is not part of a system yet.
pub const VPOS: usize = usize::MAX;

/// The procedure registered under a `ly:` name, e.g. a callback made with
/// `MAKE_SCHEME_CALLBACK`; looked up once per call site.
macro_rules! core_proc {
    ($name:expr) => {{
        thread_local! {
            static PROC: ::std::cell::Cell<Option<::lilytub_scheme::Value>> = const { ::std::cell::Cell::new(None) };
        }
        PROC.with(|cache| match cache.get() {
            Some(v) => v,
            None => {
                let v = ::lilytub_scheme::module::core_ref($name);
                cache.set(Some(v));
                v
            }
        })
    }};
}
pub(crate) use core_proc;

/// `Dimension_cache`: offset from the parent, extent, and the parent on one axis.
struct DimensionCache {
    extent: Cell<Option<Interval>>,
    offset: Cell<Option<f64>>,
    parent: Cell<Option<&'static Grob>>,
}

impl DimensionCache {
    fn new() -> DimensionCache {
        DimensionCache { extent: Cell::new(None), offset: Cell::new(None), parent: Cell::new(None) }
    }

    fn copy(&self) -> DimensionCache {
        DimensionCache { extent: Cell::new(self.extent.get()), offset: Cell::new(self.offset.get()), parent: Cell::new(self.parent.get()) }
    }

    /// Forgets offset and extent; the parent stays.
    fn clear(&self) {
        self.extent.set(None);
        self.offset.set(None);
    }
}

/// The C++ class of a grob.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GrobClass {
    Item,
    Spanner,
    PaperColumn,
    System,
}

/// The members the subclasses add to `Grob`.
enum ClassData {
    Item(ItemData),
    Spanner(SpannerData),
    PaperColumn(ItemData, PaperColumnData),
    System(SpannerData, SystemData),
}

pub struct Grob {
    /// The Scheme object wrapping this grob (`self_scm`).
    this: Cell<Value>,
    dim_cache: [DimensionCache; 2],
    layout: Cell<Option<&'static OutputDef>>,
    original: Cell<Option<&'static Grob>>,
    immutable_property_alist: Cell<Value>,
    mutable_property_alist: Cell<Value>,
    object_alist: Cell<Value>,
    /// Key filters (`property::key_bit`) of the mutable property and
    /// object alists, which are only changed through the grob.
    mutable_keys: Cell<u64>,
    object_keys: Cell<u64>,
    /// The index of the immutable property alist, once looked up.
    immutable_index: Cell<Option<&'static property::AlistIndex>>,
    interfaces: Cell<Value>,
    class: ClassData,
}

/// Grobs are compared by identity, as pointers are upstream.
impl PartialEq for Grob {
    fn eq(&self, other: &Grob) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Grob {}

impl Hash for Grob {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::ptr::hash(self, state);
    }
}

impl std::fmt::Debug for Grob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#<Grob {} >", self.name())
    }
}

impl Object for Grob {
    fn type_name(&self) -> &'static str {
        "Grob"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#<Grob ");
        out.push_str(&self.name());
        out.push_str(" >");
    }
}

/// `scm_to_double`: the conversion `from_scm<Real>` applies when no
/// fallback is given.
fn scm_to_double(v: Value) -> R<f64> {
    match number::to_f64(v) {
        Some(f) => Ok(f),
        None => error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("real number"), v]),
            Value::list(&[v]),
        ),
    }
}

/// `has_interface<T> (g)`: whether `g` exists and has the interface.
pub fn has_interface(g: Option<&Grob>, interface: Value) -> bool {
    g.is_some_and(|g| g.internal_has_interface(interface))
}

impl Grob {
    // ---- life & death --------------------------------------------------------

    fn alloc(immutable: Value, class: ClassData) -> &'static Grob {
        let value = Value::foreign(Grob {
            this: Cell::new(Value::FALSE),
            dim_cache: [DimensionCache::new(), DimensionCache::new()],
            layout: Cell::new(None),
            original: Cell::new(None),
            immutable_property_alist: Cell::new(immutable),
            mutable_property_alist: Cell::new(Value::NIL),
            object_alist: Cell::new(Value::NIL),
            mutable_keys: Cell::new(0),
            object_keys: Cell::new(0),
            immutable_index: Cell::new(None),
            interfaces: Cell::new(Value::NIL),
            class,
        });
        let grob = value.downcast::<Grob>().expect("grob");
        grob.this.set(value);
        grob
    }

    /// `Grob::Grob (SCM basicprops)`: the part of construction all classes share.
    fn construct(basicprops: Value, class: ClassData) -> R<&'static Grob> {
        let me = Grob::alloc(basicprops, class);

        let meta = me.get_property(sym!("meta"))?;
        if meta.is_pair() {
            // Like upstream, fails if the meta field lacks `interfaces`.
            let interfaces = match assq(sym!("interfaces"), meta) {
                Some(handle) => handle.cdr()?,
                None => return error::wrong_type("cdr", 1, Value::FALSE),
            };
            me.interfaces.set(interfaces);

            if let Some(object_cbs) = assq(sym!("object-callbacks"), meta) {
                let mut s = object_cbs.cdr()?;
                while let Some(p) = s.as_pair() {
                    me.set_object(p.car().car()?, p.car().cdr()?);
                    s = p.cdr();
                }
            }
        }

        if me.get_property_data(sym!("X-extent")).is_nil() {
            me.set_property(sym!("X-extent"), core_proc!("ly:grob::stencil-width"))?;
        }
        if me.get_property_data(sym!("Y-extent")).is_nil() {
            let height = UnpurePureContainer::make(core_proc!("ly:grob::stencil-height"), Some(core_proc!("ly:grob::pure-stencil-height")));
            me.set_property(sym!("Y-extent"), height)?;
        }
        if me.get_property_data(sym!("vertical-skylines")).is_nil() {
            let skylines = UnpurePureContainer::make(
                core_proc!("ly:grob::simple-vertical-skylines-from-extents"),
                Some(core_proc!("ly:grob::pure-simple-vertical-skylines-from-extents")),
            );
            me.set_property(sym!("vertical-skylines"), skylines)?;
        }
        if me.get_property_data(sym!("horizontal-skylines")).is_nil() {
            let skylines = UnpurePureContainer::make(
                core_proc!("ly:grob::simple-horizontal-skylines-from-extents"),
                Some(core_proc!("ly:grob::pure-simple-horizontal-skylines-from-extents")),
            );
            me.set_property(sym!("horizontal-skylines"), skylines)?;
        }
        Ok(me)
    }

    /// `Grob::Grob (Grob const &)`: the part of copying all classes share.
    /// Parents, offsets and extents are copied; objects and layout are not.
    fn construct_copy(s: &Grob, class: ClassData) -> &'static Grob {
        let value = Value::foreign(Grob {
            this: Cell::new(Value::FALSE),
            dim_cache: [s.dim_cache[0].copy(), s.dim_cache[1].copy()],
            layout: Cell::new(None),
            original: Cell::new(Some(s.me())),
            immutable_property_alist: Cell::new(s.immutable_property_alist.get()),
            mutable_property_alist: Cell::new(ly_alist_copy(s.mutable_property_alist.get())),
            object_alist: Cell::new(Value::NIL),
            mutable_keys: Cell::new(s.mutable_keys.get()),
            object_keys: Cell::new(0),
            immutable_index: Cell::new(s.immutable_index.get()),
            interfaces: Cell::new(s.interfaces.get()),
            class,
        });
        let grob = value.downcast::<Grob>().expect("grob");
        grob.this.set(value);
        grob
    }

    /// `clone ()`: a copy of the same class, whose `original ()` is this grob.
    pub fn clone_grob(&self) -> &'static Grob {
        match &self.class {
            ClassData::Item(_) => Item::new_copy(self).grob(),
            ClassData::PaperColumn(_, col) => PaperColumn::new_copy(self, col).grob(),
            ClassData::Spanner(_) => Spanner::new_copy(self).grob(),
            ClassData::System(..) => System::new_copy(self).grob(),
        }
    }

    /// `unsmob<Grob>`.
    pub fn unsmob(v: Value) -> Option<&'static Grob> {
        v.downcast::<Grob>()
    }

    pub fn self_scm(&self) -> Value {
        self.this.get()
    }

    /// This grob as the `&'static` reference other grobs store.
    pub fn me(&self) -> &'static Grob {
        self.this.get().downcast::<Grob>().expect("grob")
    }

    pub fn class(&self) -> GrobClass {
        match self.class {
            ClassData::Item(_) => GrobClass::Item,
            ClassData::Spanner(_) => GrobClass::Spanner,
            ClassData::PaperColumn(..) => GrobClass::PaperColumn,
            ClassData::System(..) => GrobClass::System,
        }
    }

    pub fn class_name(&self) -> &'static str {
        match self.class {
            ClassData::Item(_) => "Item",
            ClassData::Spanner(_) => "Spanner",
            ClassData::PaperColumn(..) => "Paper_column",
            ClassData::System(..) => "System",
        }
    }

    /// `dynamic_cast<Item *>`: an item or a paper column.
    pub fn as_item(&self) -> Option<Item> {
        self.item_data().map(|_| Item(self.me()))
    }

    /// `dynamic_cast<Spanner *>`: a spanner or a system.
    pub fn as_spanner(&self) -> Option<Spanner> {
        self.spanner_data().map(|_| Spanner(self.me()))
    }

    /// `dynamic_cast<Paper_column *>`.
    pub fn as_paper_column(&self) -> Option<PaperColumn> {
        self.paper_column_data().map(|_| PaperColumn(Item(self.me())))
    }

    /// `dynamic_cast<System *>`.
    pub fn as_system(&self) -> Option<System> {
        self.system_data().map(|_| System(Spanner(self.me())))
    }

    fn item_data(&self) -> Option<&ItemData> {
        match &self.class {
            ClassData::Item(item) | ClassData::PaperColumn(item, _) => Some(item),
            _ => None,
        }
    }

    fn spanner_data(&self) -> Option<&SpannerData> {
        match &self.class {
            ClassData::Spanner(spanner) | ClassData::System(spanner, _) => Some(spanner),
            _ => None,
        }
    }

    fn paper_column_data(&self) -> Option<&PaperColumnData> {
        match &self.class {
            ClassData::PaperColumn(_, column) => Some(column),
            _ => None,
        }
    }

    fn system_data(&self) -> Option<&SystemData> {
        match &self.class {
            ClassData::System(_, system) => Some(system),
            _ => None,
        }
    }

    // ---- R/O access ------------------------------------------------------------

    pub fn layout(&self) -> Option<&'static OutputDef> {
        self.layout.get()
    }

    /// Upstream sets the layout from `System::typeset_grob` and
    /// `Paper_score::typeset_system` only.
    pub fn set_layout(&self, layout: Option<&'static OutputDef>) {
        self.layout.set(layout);
    }

    /// The layout, or a Scheme error where upstream would dereference a
    /// null pointer.
    fn layout_or_error(&self) -> R<&'static OutputDef> {
        match self.layout.get() {
            Some(layout) => Ok(layout),
            None => error::misc("ly:grob-layout", "grob ~a has no layout (it was not typeset in a system)", &[Value::string(self.name())]),
        }
    }

    /// The grob this one was cloned from.
    pub fn original(&self) -> Option<&'static Grob> {
        self.original.get()
    }

    pub fn interfaces(&self) -> Value {
        self.interfaces.get()
    }

    /// `add_interface`: prepends to the interface list.
    fn add_interface(&self, sym: Value) {
        self.interfaces.set(Value::cons(sym, self.interfaces.get()));
    }

    // ---- stencils ----------------------------------------------------------------

    /// The `stencil` property if it is a stencil; nothing for a dead grob.
    pub fn get_stencil(&self) -> R<Option<&'static Stencil>> {
        if !self.is_live() {
            return Ok(None);
        }
        let stil = self.get_property(sym!("stencil"))?;
        Ok(as_stencil(stil))
    }

    /// The stencil as it is output: with whiteout, cause, rotation, colour
    /// and output attributes applied.
    pub fn get_print_stencil(&self) -> R<Stencil> {
        let stil = self.get_property(sym!("stencil"))?;

        let mut retval = Stencil::default();
        if let Some(m) = as_stencil(stil) {
            retval = *m;
            let transparent = self.is_transparent()?;

            // Whiteout comes before colour and grob-cause, so that the
            // background is neither coloured nor a point-and-click target.
            // A transparent grob has no whiteout.
            if !transparent && (number::is_number(self.get_property(sym!("whiteout"))?) || to_bool(self.get_property(sym!("whiteout"))?)) {
                let line_thickness = self.layout_or_error()?.get_dimension(sym!("line-thickness"))?;
                let mut whiteout_color = self.get_property(sym!("whiteout-color"))?;
                if !(whiteout_color.is_string() || whiteout_color.is_pair()) {
                    whiteout_color = Value::str("white");
                }
                // C++ leaves the order of these two property reads open.
                let style = self.get_property(sym!("whiteout-style"))?;
                let whiteout = self.get_property(sym!("whiteout"))?;
                let whited =
                    apply(lily!("stencil-whiteout"), &[retval.to_value(), style, whiteout, Value::real(line_thickness), whiteout_color])?;
                retval = match as_stencil(whited) {
                    Some(s) => *s,
                    None => return type_error("stencil-whiteout", 0, whited, "Stencil"),
                };
            }

            if transparent {
                retval = Stencil::new(m.extent_box(), Value::NIL);
            } else {
                let expr = Value::list(&[sym!("grob-cause"), self.self_scm(), retval.expr()]);
                retval = Stencil::new(retval.extent_box(), expr);
            }

            let rot = self.get_property(sym!("rotation"))?;
            if rot.is_pair() {
                let angle = scm_to_double(rot.car()?)?;
                let x = scm_to_double(rot.cdr()?.car()?)?;
                let y = scm_to_double(rot.cdr()?.cdr()?.car()?)?;
                retval.rotate_degrees(angle, Offset::new(x, y));
            }

            let color = self.get_property(sym!("color"))?;
            if color.is_string() {
                retval = retval.in_color(color)?;
            } else if color.is_pair() {
                let r = scm_to_double(color.car()?)?;
                let g = scm_to_double(color.cdr()?.car()?)?;
                let b = scm_to_double(color.cdr()?.cdr()?.car()?)?;
                let rest = color.cdr()?.cdr()?.cdr()?;
                let a = if rest.is_pair() { scm_to_double(rest.car()?)? } else { 1.0 };
                retval = retval.in_color(Value::list(&[Value::real(r), Value::real(g), Value::real(b), Value::real(a)]))?;
            }

            let attributes = self.get_property(sym!("output-attributes"))?;
            if attributes.is_pair() {
                let expr = Value::list(&[sym!("output-attributes"), attributes, retval.expr()]);
                retval = Stencil::new(retval.extent_box(), expr);
            }
        }

        if to_bool(self.get_property(sym!("show-horizontal-skylines"))?) {
            let skylines = self.get_property(sym!("horizontal-skylines"))?;
            add_skylines(&mut retval, Axis::X, skylines)?;
        }
        if to_bool(self.get_property(sym!("show-vertical-skylines"))?) {
            let skylines = self.get_property(sym!("vertical-skylines"))?;
            add_skylines(&mut retval, Axis::Y, skylines)?;
        }
        Ok(retval)
    }

    pub fn is_transparent(&self) -> R<bool> {
        Ok(to_bool(self.get_property(sym!("transparent"))?))
    }

    // ---- class hierarchy ---------------------------------------------------------

    /// The system this grob is on (virtual `get_system ()`); known for
    /// columns after line breaking, and for other grobs through them.
    pub fn get_system(&self) -> R<Option<System>> {
        match &self.class {
            ClassData::Item(_) => item::get_system(self),
            ClassData::PaperColumn(_, column) => Ok(column.system.get()),
            ClassData::Spanner(_) | ClassData::System(..) => spanner::get_system(Spanner(self.me())),
        }
    }

    /// The static `Grob::get_system (Grob *)`: the system found by
    /// following X parents.  This is more reliable than `get_system ()`
    /// before line breaking, when there is only one system.
    pub fn get_system_of(me: &Grob) -> Option<System> {
        match me.get_x_parent() {
            Some(p) => Grob::get_system_of(p),
            None => me.as_system(),
        }
    }

    /// Virtual `do_break_processing ()`: spanners break themselves into
    /// one piece per system.
    pub fn do_break_processing(&self) -> R<()> {
        match self.as_spanner() {
            Some(sp) => sp.do_break_processing(),
            None => Ok(()),
        }
    }

    /// Virtual `find_broken_piece (System *)`.
    pub fn find_broken_piece(&self, l: System) -> R<Option<&'static Grob>> {
        if let Some(item) = self.as_item() {
            return Ok(item.find_broken_piece(l)?.map(|i| i.grob()));
        }
        if let Some(sp) = self.as_spanner() {
            return Ok(sp.find_broken_piece(l)?.map(|s| s.grob()));
        }
        Ok(None)
    }

    /// Virtual `break_breakable_item (System *)`.
    pub fn break_breakable_item(&self, sys: System) -> R<()> {
        match self.as_item() {
            Some(item) => item.break_breakable_item(sys),
            None => Ok(()),
        }
    }

    /// Replaces the grobs in object properties by their pieces on this
    /// grob's system, after line breaking; a grob without a place in a
    /// system dies.
    pub fn handle_broken_dependencies(&self) -> R<()> {
        let sp = self.as_spanner();

        // A spanner lacking a bound is not broken at all, which spares the
        // break substitution from handling that case.
        if let Some(sp) = sp
            && !(sp.get_bound(LEFT)?.is_some() && sp.get_bound(RIGHT)?.is_some())
        {
            self.suicide();
            return Ok(());
        }

        if self.original().is_some() && sp.is_some() {
            return Ok(());
        }

        if let Some(sp) = sp {
            // This is the original spanner.  Its (possibly very long)
            // grob arrays are distributed over the pieces in one pass.
            let mut s = self.object_alist.get();
            while let Some(p) = s.as_pair() {
                sp.substitute_one_mutable_property(p.car().car()?, p.car().cdr()?)?;
                s = p.cdr();
            }
        }
        let system = self.get_system()?;

        match system {
            Some(system)
                if self.is_live()
                    && self.common_refpoint(Some(system.grob()), Axis::X).is_some()
                    && self.common_refpoint(Some(system.grob()), Axis::Y).is_some() =>
            {
                self.substitute_object_links_system(system, self.object_alist.get())
            }
            // This grob has been removed from all dependencies.
            _ => {
                self.suicide();
                Ok(())
            }
        }
    }

    /// Kills the grob: it loses its properties, objects and interfaces.
    /// References to it stay valid and are dealt with by break
    /// substitution, so `original` and the broken pieces are kept.
    pub fn suicide(&self) {
        if !self.is_live() {
            return;
        }

        for cache in &self.dim_cache {
            cache.clear();
        }

        // The cause is kept for messages about uses of the dead grob.
        let cause_ent = assq(sym!("cause"), self.mutable_property_alist.get());
        self.mutable_property_alist.set(match cause_ent {
            Some(entry) => Value::list(&[entry]),
            None => Value::NIL,
        });
        self.object_alist.set(Value::NIL);
        self.object_keys.set(0);
        self.immutable_property_alist.set(Value::NIL);
        self.immutable_index.set(None);
        self.interfaces.set(Value::NIL);
    }

    /// Virtual `handle_prebroken_dependencies ()`: gives the pieces of a
    /// breakable item their own object links, and removes the pieces that
    /// are not visible at their place in the line.
    pub fn handle_prebroken_dependencies(&self) -> R<()> {
        // Kept here rather than in the item code so that access to the
        // object alist stays in one place.
        if let Some(original) = self.original() {
            // Upstream casts without a check: only items are cloned before
            // line breaking.
            let Some(it) = self.as_item() else {
                return null_dereference("Grob::handle_prebroken_dependencies", "a clone that is not an item");
            };
            self.substitute_object_links_direction(it.break_status_dir(), original.object_alist.get())?;
        }
        if let Some(item) = self.as_item()
            && !item.break_visible()?
        {
            self.suicide();
        }
        Ok(())
    }

    /// Virtual `internal_set_as_bound_of_spanner`: whether this grob
    /// agrees to be a bound of `s`.
    pub fn internal_set_as_bound_of_spanner(&self, s: Spanner, d: Direction) -> R<bool> {
        match &self.class {
            ClassData::Item(_) => Ok(s.accepts_as_bound_item(Item(self.me()))),
            ClassData::PaperColumn(..) => paper_column::internal_set_as_bound_of_spanner(PaperColumn(Item(self.me())), s, d),
            ClassData::Spanner(_) | ClassData::System(..) => Ok(false),
        }
    }

    /// Virtual `pure_find_visible_prebroken_piece`: the piece of this grob
    /// on a line running from column rank `start` to `end`, or nothing if
    /// it would not be visible there.
    pub fn pure_find_visible_prebroken_piece(&self, start: usize, end: usize) -> R<Option<&'static Grob>> {
        match self.as_item() {
            Some(item) => Ok(item.pure_find_visible_prebroken_piece(start, end)?.map(|i| i.grob())),
            None => Ok(Some(self.me())),
        }
    }

    /// Virtual `spanned_column_rank_interval ()`.
    pub fn spanned_column_rank_interval(&self) -> R<RankInterval> {
        match self.as_item() {
            Some(item) => Ok(item.spanned_column_rank_interval()),
            None => spanner::spanned_column_rank_interval(Spanner(self.me())),
        }
    }

    /// Virtual `spanned_system_rank_interval ()`.
    pub fn spanned_system_rank_interval(&self) -> R<RankInterval> {
        match self.as_item() {
            Some(item) => item.spanned_system_rank_interval(),
            None => spanner::spanned_system_rank_interval(Spanner(self.me())),
        }
    }

    // ---- offsets -------------------------------------------------------------------

    pub fn translate_axis(&self, y: f64, a: Axis) {
        if !y.is_finite() {
            self.programming_error("Infinity or NaN encountered");
            return;
        }
        let cache = &self.dim_cache[a as usize];
        cache.offset.set(Some(match cache.offset.get() {
            None => y,
            Some(offset) => offset + y,
        }));
    }

    /// The offset on axis `a` relative to `refp`, which should be an
    /// ancestor on that axis.
    pub fn relative_coordinate(&self, refp: Option<&Grob>, a: Axis) -> R<f64> {
        let mut result = 0.0;
        let mut ancestor: Option<&Grob> = Some(self);
        while ancestor != refp {
            // Running off the top means `refp` is not a reference point of
            // this grob.  That should not occur, but currently does.
            let Some(anc) = ancestor else { break };
            result += anc.get_offset(a)?;
            ancestor = anc.get_parent(a);
        }
        Ok(result)
    }

    pub fn parent_relative(&self, refp: Option<&Grob>, a: Axis) -> R<f64> {
        match self.get_parent(a) {
            Some(p) => p.relative_coordinate(refp, a),
            None => Ok(0.0),
        }
    }

    pub fn pure_relative_y_coordinate(&self, refp: Option<&Grob>, start: usize, end: usize) -> R<f64> {
        if refp == Some(self) {
            return Ok(0.0);
        }

        let cache = &self.dim_cache[Axis::Y as usize];
        let off;
        if let Some(offset) = cache.offset.get() {
            if to_bool(self.get_property(sym!("pure-Y-offset-in-progress"))?) {
                self.programming_error("cyclic chain in pure-Y-offset callbacks");
            }
            off = offset;
        } else {
            let proc = self.get_property_data(sym!("Y-offset"));

            cache.offset.set(Some(0.0));
            self.set_property(sym!("pure-Y-offset-in-progress"), Value::TRUE)?;
            off = to_real(call_pure_function(proc, &[self.self_scm()], start, end)?, 0.0);
            self.del_property(sym!("pure-Y-offset-in-progress"));
            cache.offset.set(None);
        }

        // The child of a VerticalAlignment gets its translation simulated,
        // unless a cached offset shows that the alignment was done already.
        if let Some(p) = self.get_y_parent() {
            let mut trans = 0.0;
            if has_interface(Some(p), sym!("align-interface")) && cache.offset.get().is_none() {
                trans = missing::align_interface_get_pure_child_y_translation(p, self, start, end)?;
            }
            return Ok(off + trans + p.pure_relative_y_coordinate(refp, start, end)?);
        }
        Ok(off)
    }

    /// The offset relative to the parent, computing it if necessary.
    pub fn get_offset(&self, a: Axis) -> R<f64> {
        let cache = &self.dim_cache[a as usize];
        if let Some(offset) = cache.offset.get() {
            return Ok(offset);
        }

        let sym = axis_offset_symbol(a);
        cache.offset.set(Some(0.0));

        // The callback may translate the grob, or kill it.
        let off = to_real(self.get_property(sym)?, 0.0);
        match cache.offset.get() {
            Some(offset) => {
                cache.offset.set(Some(offset + off));
                self.del_property(sym);
                Ok(offset + off)
            }
            None => Ok(0.0),
        }
    }

    pub fn maybe_pure_coordinate(&self, refp: Option<&Grob>, a: Axis, pure: bool, start: usize, end: usize) -> R<f64> {
        if pure && a != Axis::Y {
            self.programming_error("tried to get pure X-offset");
        }
        if pure && a == Axis::Y { self.pure_relative_y_coordinate(refp, start, end) } else { self.relative_coordinate(refp, a) }
    }

    // ---- extents -------------------------------------------------------------------

    pub fn flush_extent_cache(&self, axis: Axis) {
        let cache = &self.dim_cache[axis as usize];
        if cache.extent.get().is_some() {
            // Not accurate: this removes the property, so that a callback
            // is not called again.
            if axis == Axis::X {
                self.del_property(sym!("X-extent"));
            } else {
                self.del_property(sym!("Y-extent"));
            }
            cache.extent.set(None);
            if let Some(parent) = self.get_parent(axis) {
                parent.flush_extent_cache(axis);
            }
        }
    }

    /// The extent on axis `a` relative to `refp`.
    pub fn extent(&self, refp: Option<&Grob>, a: Axis) -> R<Interval> {
        let offset = self.relative_coordinate(refp, a)?;
        let cache = &self.dim_cache[a as usize];
        let mut real_ext = Interval::EMPTY;
        if let Some(extent) = cache.extent.get() {
            real_ext = extent;
        } else {
            // The order matters: the extent callback may kill the grob.
            let ext = if a == Axis::X { self.get_property(sym!("X-extent"))? } else { self.get_property(sym!("Y-extent"))? };
            if is_number_pair(ext) {
                real_ext.unite(Interval::from_value(ext));
            }

            let min_ext =
                if a == Axis::X { self.get_property(sym!("minimum-X-extent"))? } else { self.get_property(sym!("minimum-Y-extent"))? };
            if is_number_pair(min_ext) {
                real_ext.unite(Interval::from_value(min_ext));
            }

            cache.extent.set(Some(real_ext));
        }

        // Shifting by an infinite offset would give NaN.
        if !offset.is_infinite() {
            real_ext.translate(offset);
        } else {
            self.warning(&format!("ignored infinite {}-offset", if a == Axis::X { "X" } else { "Y" }));
        }

        Ok(real_ext)
    }

    /// Virtual `pure_y_extent`: an estimate of the vertical extent for a
    /// line running from column rank `start` to `end`.
    pub fn pure_y_extent(&self, refp: Option<&Grob>, start: usize, end: usize) -> R<Interval> {
        match self.as_item() {
            Some(item) => item.pure_y_extent(refp, start, end),
            None => self.grob_pure_y_extent(refp, start, end),
        }
    }

    /// `Grob::pure_y_extent`, the implementation items build upon.
    fn grob_pure_y_extent(&self, refp: Option<&Grob>, start: usize, end: usize) -> R<Interval> {
        let iv_scm = self.get_pure_property(sym!("Y-extent"), start, end)?;
        let mut iv = if is_real_pair(iv_scm) { Interval::from_value(iv_scm) } else { Interval::EMPTY };
        let offset = self.pure_relative_y_coordinate(refp, start, end)?;

        let min_ext = self.get_property(sym!("minimum-Y-extent"))?;

        // An empty extent stays empty: hara-kiri spanners rely on that.
        if !iv.is_empty() && is_number_pair(min_ext) {
            iv.unite(Interval::from_value(min_ext));
        }

        if !iv.is_empty() {
            iv.translate(offset);
        }
        Ok(iv)
    }

    pub fn maybe_pure_extent(&self, refp: Option<&Grob>, a: Axis, pure: bool, start: usize, end: usize) -> R<Interval> {
        if pure && a == Axis::Y { self.pure_y_extent(refp, start, end) } else { self.extent(refp, a) }
    }

    /// Orders grobs by their starting column.
    pub fn less(g1: &Grob, g2: &Grob) -> R<bool> {
        Ok(g1.spanned_column_rank_interval()?.at(LEFT) < g2.spanned_column_rank_interval()?.at(LEFT))
    }

    // ---- refpoints -----------------------------------------------------------------

    /// The closest grob that is an ancestor (or the grob itself) of both
    /// this grob and `s` on axis `a`.
    pub fn common_refpoint(&self, s: Option<&Grob>, a: Axis) -> Option<&'static Grob> {
        let mut balance: i64 = 0;
        let mut c: Option<&Grob> = Some(self);
        while let Some(g) = c {
            c = g.get_parent(a);
            balance += 1;
        }
        let mut d = s;
        while let Some(g) = d {
            d = g.get_parent(a);
            balance -= 1;
        }

        // Cut the ancestries down to the same length.
        c = Some(self);
        while balance > 0 {
            c = c.and_then(|g| g.get_parent(a));
            balance -= 1;
        }
        d = s;
        while balance < 0 {
            d = d.and_then(|g| g.get_parent(a));
            balance += 1;
        }

        // Find the point where the lineages converge.
        while c != d {
            c = c.and_then(|g| g.get_parent(a));
            d = d.and_then(|g| g.get_parent(a));
        }
        c.map(Grob::me)
    }

    pub fn set_x_parent(&self, e: Option<&'static Grob>) {
        self.dim_cache[Axis::X as usize].parent.set(e);
    }

    pub fn set_y_parent(&self, e: Option<&'static Grob>) {
        self.dim_cache[Axis::Y as usize].parent.set(e);
    }

    pub fn set_parent(&self, e: Option<&'static Grob>, a: Axis) {
        self.dim_cache[a as usize].parent.set(e);
    }

    pub fn get_x_parent(&self) -> Option<&'static Grob> {
        self.dim_cache[Axis::X as usize].parent.get()
    }

    pub fn get_y_parent(&self) -> Option<&'static Grob> {
        self.dim_cache[Axis::Y as usize].parent.get()
    }

    pub fn get_parent(&self, a: Axis) -> Option<&'static Grob> {
        self.dim_cache[a as usize].parent.get()
    }

    /// Makes the parents refer to the pieces that live on this grob's
    /// system, or that have its break direction.
    pub fn fixup_refpoint(&self) -> R<()> {
        for ax in Axis::BOTH {
            let Some(parent) = self.get_parent(ax) else { continue };

            if parent.get_system()? != self.get_system()?
                && let Some(system) = self.get_system()?
            {
                let newparent = parent.find_broken_piece(system)?;
                self.set_parent(newparent, ax);
            }

            if let Some(i) = self.as_item()
                && let Some(parenti) = parent.as_item()
            {
                let my_dir = i.break_status_dir();
                if my_dir != parenti.break_status_dir() {
                    let newparent = parenti.find_prebroken_piece(my_dir);
                    self.set_parent(newparent.map(|p| p.grob()), ax);
                }
            }
        }
        Ok(())
    }

    /// Whether `possible_ancestor` is this grob or one of its ancestors on axis `a`.
    pub fn has_in_ancestry(&self, possible_ancestor: Option<&Grob>, a: Axis) -> bool {
        let mut parent: Option<&Grob> = Some(self);
        while let Some(p) = parent {
            if Some(p) == possible_ancestor {
                return true;
            }
            parent = p.get_parent(a);
        }
        false
    }

    // ---- vertical ordering ---------------------------------------------------------

    /// The outermost grob with the `align-interface` among `g` and its Y ancestors.
    pub fn get_root_vertical_alignment(g: Option<&'static Grob>) -> Option<&'static Grob> {
        get_maybe_root_vertical_alignment(g, None)
    }

    /// The closest axis group among `g` and its Y ancestors whose parent
    /// is a vertical alignment: its staff, typically.
    pub fn get_vertical_axis_group(g: Option<&'static Grob>) -> Option<&'static Grob> {
        let g = g?;
        let parent = g.get_y_parent()?;
        if has_interface(Some(g), sym!("axis-group-interface")) && has_interface(Some(parent), sym!("align-interface")) {
            return Some(g);
        }
        Grob::get_vertical_axis_group(Some(parent))
    }

    pub fn get_vertical_axis_group_index(g: &'static Grob) -> R<i32> {
        let Some(val) = Grob::get_root_vertical_alignment(Some(g)) else { return Ok(-1) };
        let vax = Grob::get_vertical_axis_group(Some(g));
        let elts = extract_grob_set(Some(val), sym!("elements"))?;
        for (i, elt) in elts.iter().enumerate() {
            if Some(*elt) == vax {
                return Ok(i as i32);
            }
        }
        g.programming_error("could not find this grob's vertical axis group in the vertical alignment");
        Ok(-1)
    }

    pub fn vertical_less(g1: &'static Grob, g2: &'static Grob) -> R<bool> {
        Grob::internal_vertical_less(g1, g2, false)
    }

    pub fn pure_vertical_less(g1: &'static Grob, g2: &'static Grob) -> R<bool> {
        Grob::internal_vertical_less(g1, g2, true)
    }

    pub fn internal_vertical_less(g1: &'static Grob, g2: &'static Grob, pure: bool) -> R<bool> {
        let Some(vag) = Grob::get_root_vertical_alignment(Some(g1)) else {
            g1.programming_error("grob does not belong to a VerticalAlignment?");
            return Ok(false);
        };

        let ag1 = Grob::get_vertical_axis_group(Some(g1));
        let ag2 = Grob::get_vertical_axis_group(Some(g2));

        let elts = extract_grob_set(Some(vag), sym!("elements"))?;

        if ag1 == ag2 && !pure {
            let common = g1.common_refpoint(Some(g2), Axis::Y);
            // C++ leaves the order of the two coordinate computations open.
            let y1 = g1.relative_coordinate(common, Axis::Y)?;
            let y2 = g2.relative_coordinate(common, Axis::Y)?;
            return Ok(y1 > y2);
        }

        for elt in elts {
            if Some(elt) == ag1 {
                return Ok(true);
            }
            if Some(elt) == ag2 {
                return Ok(false);
            }
        }

        g1.programming_error("could not place this grob in its axis group");
        Ok(false)
    }

    // ---- causes --------------------------------------------------------------------

    /// The stream event in the `cause` property, if it is one.
    pub fn event_cause(&self) -> R<Option<&'static Prob>> {
        Ok(as_stream_event(self.get_property(sym!("cause"))?))
    }

    /// The stream event found by following `cause` through grobs.
    pub fn ultimate_event_cause(&self) -> R<Option<&'static Prob>> {
        let mut cause = self.get_property(sym!("cause"))?;
        while let Some(g) = Grob::unsmob(cause) {
            cause = g.get_property(sym!("cause"))?;
        }
        Ok(as_stream_event(cause))
    }

    // ---- messages ------------------------------------------------------------------

    /// The input location of the event that caused this grob.  Upstream
    /// runs callbacks on `cause` here as well; a callback that throws
    /// counts as no cause, since messages have no way to fail.
    fn origin(&self) -> Option<Input> {
        self.ultimate_event_cause().ok().flatten().map(Prob::origin)
    }

    pub fn error(&self, s: &str) -> ! {
        match self.origin() {
            Some(input) => input.error(s),
            None => warn::error(s, ""),
        }
    }

    pub fn programming_error(&self, s: &str) {
        match self.origin() {
            Some(input) => input.programming_error(s),
            None => warn::programming_error(s, ""),
        }
    }

    pub fn non_fatal_error(&self, s: &str) {
        match self.origin() {
            Some(input) => input.non_fatal_error(s),
            None => warn::non_fatal_error(s, ""),
        }
    }

    pub fn warning(&self, s: &str) {
        match self.origin() {
            Some(input) => input.warning(s),
            None => warn::warning(s, ""),
        }
    }

    pub fn deprecation_warning(&self, s: &str) {
        match self.origin() {
            Some(input) => input.deprecation_warning(s),
            None => {
                warn::deprecation_warning(s, "");
            }
        }
    }

    pub fn message(&self, s: &str) {
        match self.origin() {
            Some(input) => input.message(s),
            None => warn::message(s, true, ""),
        }
    }

    pub fn debug_output(&self, s: &str) {
        match self.origin() {
            Some(input) => input.debug_output(s),
            None => warn::debug_output(s, true, ""),
        }
    }

    /// The name in the `meta` property, or `dead` and the class name for a
    /// grob that has lost its properties.  Like `origin`, this cannot fail.
    pub fn name(&self) -> String {
        let meta = self.get_property(sym!("meta")).unwrap_or(Value::NIL);
        let nm = assq(sym!("name"), meta).and_then(|handle| handle.as_pair()).map_or(Value::NIL, |p| p.cdr());
        match nm.symbol_name() {
            Some(name) => name.to_owned(),
            None => format!("dead {}", self.class_name()),
        }
    }

    // ---- cross-staff ---------------------------------------------------------------

    /// Whether there is a vertical alignment among this grob's Y ancestors
    /// up to and including `commony`.
    pub fn check_cross_staff(&self, commony: Option<&Grob>) -> bool {
        if has_interface(commony, sym!("align-interface")) {
            return true;
        }
        let mut g: Option<&Grob> = Some(self);
        while let Some(grob) = g {
            if Some(grob) == commony {
                break;
            }
            if grob.internal_has_interface(sym!("align-interface")) {
                return true;
            }
            g = grob.get_y_parent();
        }
        false
    }
}

/// Draws the outlines of a grob's skylines along axis `a` on top of its
/// stencil (`show-horizontal-skylines`, `show-vertical-skylines`).
fn add_skylines(retval: &mut Stencil, a: Axis, skyp_scm: Value) -> R<()> {
    let Some(points) = missing::skyline_pair_to_points(skyp_scm, a)? else { return Ok(()) };
    for (d, points) in [LEFT, RIGHT].into_iter().zip(points) {
        let sky_stil = points_to_line_stencil(0.1, &points);
        let rgb = match (a, d) {
            (Axis::X, LEFT) => [1.0, 1.0, 0.0],
            (Axis::X, _) => [0.0, 1.0, 0.0],
            (Axis::Y, LEFT) => [0.0, 1.0, 1.0],
            (Axis::Y, _) => [1.0, 0.0, 1.0],
        };
        let color = Value::list(&[Value::real(rgb[0]), Value::real(rgb[1]), Value::real(rgb[2]), Value::real(1.0)]);
        retval.add_stencil(&sky_stil.in_color(color)?);
    }
    Ok(())
}

/// The error for a situation in which upstream dereferences a null pointer
/// (and crashes): `function` is the upstream function, `what` describes
/// the object that is missing.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `is_scm<Interval>`: a pair of real numbers.
fn is_real_pair(v: Value) -> bool {
    v.as_pair().is_some_and(|p| number::is_real(p.car()) && number::is_real(p.cdr()))
}

/// `ly_alist_copy`: copies the list and its entries, not keys and values.
fn ly_alist_copy(alist: Value) -> Value {
    let mut entries = Vec::new();
    let mut s = alist;
    while let Some(p) = s.as_pair() {
        // Upstream takes car and cdr of every element unchecked.
        let entry = p.car().as_pair().expect("alist entry");
        entries.push(Value::cons(entry.car(), entry.cdr()));
        s = p.cdr();
    }
    Value::list(&entries)
}

fn get_maybe_root_vertical_alignment(g: Option<&'static Grob>, maybe: Option<&'static Grob>) -> Option<&'static Grob> {
    let Some(g) = g else { return maybe };
    if has_interface(Some(g), sym!("align-interface")) {
        return get_maybe_root_vertical_alignment(g.get_y_parent(), Some(g));
    }
    get_maybe_root_vertical_alignment(g.get_y_parent(), maybe)
}

// ---- refpoints ---------------------------------------------------------------------

pub fn common_refpoint_of_list(elist: Value, common: Option<&'static Grob>, a: Axis) -> Option<&'static Grob> {
    let mut common = common;
    let mut elist = elist;
    while let Some(p) = elist.as_pair() {
        if let Some(s) = Grob::unsmob(p.car()) {
            common = match common {
                Some(c) => c.common_refpoint(Some(s), a),
                None => Some(s),
            };
        }
        elist = p.cdr();
    }
    common
}

/// `common_refpoint_of_array`, for a vector or a set of grobs.
pub fn common_refpoint_of_array<'a>(
    arr: impl IntoIterator<Item = &'a &'static Grob>,
    common: Option<&'static Grob>,
    a: Axis,
) -> Option<&'static Grob> {
    let mut common = common;
    for g in arr {
        common = match common {
            Some(c) => c.common_refpoint(Some(*g), a),
            None => Some(*g),
        };
    }
    common
}

// ---- extents -----------------------------------------------------------------------

/// The extent, or the grob's position if it has no extent.
pub fn robust_relative_extent(me: &Grob, refpoint: Option<&Grob>, a: Axis) -> R<Interval> {
    let mut ext = me.extent(refpoint, a)?;
    if ext.is_empty() {
        ext.add_point(me.relative_coordinate(refpoint, a)?);
    }
    Ok(ext)
}

pub fn robust_relative_pure_y_extent(me: &Grob, refpoint: Option<&Grob>, start: usize, end: usize) -> R<Interval> {
    let mut ext = me.pure_y_extent(refpoint, start, end)?;
    if ext.is_empty() {
        ext.add_point(me.pure_relative_y_coordinate(refpoint, start, end)?);
    }
    Ok(ext)
}

/// Removes duplicates, keeping the first occurrence of each grob.
pub fn uniquify(grobs: &mut Vec<&'static Grob>) {
    let mut seen: HashSet<*const Grob> = HashSet::with_capacity(grobs.len());
    grobs.retain(|g| seen.insert(*g as *const Grob));
}

// ---- callbacks ---------------------------------------------------------------------

fn grob_stencil_extent(me: &Grob, a: Axis) -> R {
    let mut e = Interval::EMPTY;
    if let Some(m) = me.get_stencil()? {
        e = m.extent(a);
    }
    Ok(e.to_value())
}

/// The callbacks made with `MAKE_SCHEME_CALLBACK`; the Scheme procedure
/// of each is `ly:grob::` plus its name with dashes.  Where upstream uses
/// the procedure object (`Grob::stencil_height_proc`), use
/// `core_proc! ("ly:grob::stencil-height")`.
impl Grob {
    pub fn stencil_height(smob: Value) -> R {
        let me = assert_smob::<Grob>("stencil_height", 1, smob, "Grob")?;
        grob_stencil_extent(me, Axis::Y)
    }

    /// The height of the stencil if that is known without a callback.
    pub fn pure_stencil_height(smob: Value, _beg: Value, _end: Value) -> R {
        let me = assert_smob::<Grob>("pure_stencil_height", 1, smob, "Grob")?;
        if as_stencil(me.get_property_data(sym!("stencil"))).is_some() {
            return grob_stencil_extent(me, Axis::Y);
        }
        Ok(Interval::EMPTY.to_value())
    }

    /// An offset of 0 that makes the Y parent position its children first.
    pub fn y_parent_positioning(smob: Value) -> R {
        let me = assert_smob::<Grob>("y_parent_positioning", 1, smob, "Grob")?;
        if let Some(par) = me.get_y_parent() {
            par.get_property(sym!("positioning-done"))?;
        }
        Ok(Value::real(0.0))
    }

    /// An offset of 0 that makes the X parent position its children first.
    pub fn x_parent_positioning(smob: Value) -> R {
        let me = assert_smob::<Grob>("x_parent_positioning", 1, smob, "Grob")?;
        if let Some(par) = me.get_x_parent() {
            par.get_property(sym!("positioning-done"))?;
        }
        Ok(Value::real(0.0))
    }

    pub fn stencil_width(smob: Value) -> R {
        let me = assert_smob::<Grob>("stencil_width", 1, smob, "Grob")?;
        grob_stencil_extent(me, Axis::X)
    }
}

pub(crate) fn init() {
    prim!("ly:grob::stencil-height", 1, 0, false, |a| Grob::stencil_height(a[0]));
    prim!("ly:grob::pure-stencil-height", 3, 0, false, |a| Grob::pure_stencil_height(a[0], a[1], a[2]));
    prim!("ly:grob::y-parent-positioning", 1, 0, false, |a| Grob::y_parent_positioning(a[0]));
    prim!("ly:grob::x-parent-positioning", 1, 0, false, |a| Grob::x_parent_positioning(a[0]));
    prim!("ly:grob::stencil-width", 1, 0, false, |a| Grob::stencil_width(a[0]));

    grob_array::init();
    pointer_group_interface::init();
    property::init();
    scheme::init();
    item::init();
    spanner::init();
    paper_column::init();
    system::init();
}
