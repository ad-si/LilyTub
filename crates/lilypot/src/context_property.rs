//! Grob property overrides stored in contexts, and the application of
//! property operations (lily/context-property.cc).
//!
//! A context property named after a grob holds a `Grob_properties`
//! object: the property alist in effect for that grob in that context.
//! The alist shares its tail (`based_on`) with the alist of the nearest
//! enclosing context that has one.

use std::cell::Cell;

use lilypot_scheme::{Object, R, Value, apply, prim, sym};

use crate::context::{Context, find_top_context};
use crate::nested_property::{assoc_tail, assq_tail, evict_from_alist, nalist_to_alist, nested_create_alist, partial_list_copy};
use crate::scm::assert_type;
use crate::type_check::type_check_assignment;
use crate::warn;

pub struct GrobProperties {
    alist: Cell<Value>,
    based_on: Cell<Value>,
    /// `alist` with nested overrides resolved, valid while `alist` is
    /// `cooked_from`.
    cooked: Cell<Value>,
    cooked_from: Cell<Value>,
    /// Number of entries of `alist` that are not plain `(symbol . value)`.
    nested: Cell<i32>,
}

impl Object for GrobProperties {
    fn type_name(&self) -> &'static str {
        "Grob_properties"
    }
}

impl GrobProperties {
    pub fn make(alist: Value, based_on: Value) -> Value {
        Value::foreign(GrobProperties {
            alist: Cell::new(alist),
            based_on: Cell::new(based_on),
            cooked: Cell::new(alist),
            cooked_from: Cell::new(alist),
            nested: Cell::new(0),
        })
    }
}

fn as_props(v: Value) -> Option<&'static GrobProperties> {
    v.downcast::<GrobProperties>()
}

/// Access to the property alist of the grob `symbol` in `context`.
pub struct GrobPropertyInfo {
    context: &'static Context,
    symbol: Value,
    props: Option<&'static GrobProperties>,
}

impl GrobPropertyInfo {
    pub fn new(context: &'static Context, symbol: Value) -> GrobPropertyInfo {
        GrobPropertyInfo { context, symbol, props: None }
    }

    pub fn is_set(&self) -> bool {
        self.props.is_some()
    }

    /// The info for the nearest context at or above this one that has an
    /// alist for the grob.
    fn find(&mut self) -> GrobPropertyInfo {
        if self.props.is_none()
            && let Some((c, res)) = self.context.where_defined(self.symbol)
        {
            if !std::ptr::eq(c, self.context) {
                return GrobPropertyInfo { context: c, symbol: self.symbol, props: as_props(res) };
            }
            self.props = as_props(res);
        }
        GrobPropertyInfo { context: self.context, symbol: self.symbol, props: self.props }
    }

    /// Whether this very context has an alist for the grob.
    fn check(&mut self) -> bool {
        if self.props.is_none() {
            self.props = self.context.here_defined(self.symbol).and_then(as_props);
        }
        self.props.is_some()
    }

    /// Makes sure this context has its own alist, based on the global one.
    fn create(&mut self) -> R<bool> {
        if self.check() {
            return Ok(true);
        }
        let g = find_top_context(self.context);
        if !g.is_global() {
            // The context is probably dead.
            return Ok(false);
        }
        // Don't mess with MIDI, which has no grob definitions.
        let current = if std::ptr::eq(g, self.context) { None } else { g.here_defined(self.symbol) };
        let Some(current) = current else { return Ok(false) };
        let Some(def) = as_props(current) else {
            warn::programming_error("Grob definition expected", "");
            return Ok(false);
        };
        let props = GrobProperties::make(def.alist.get(), def.alist.get());
        self.context.set_property(self.symbol, props)?;
        self.props = as_props(props);
        Ok(self.props.is_some())
    }

    /// Pushes one override.  `grob_property_path` with more than one
    /// element addresses a nested property, e.g.
    /// `(bound-details left text)`.  The returned cell can be passed to
    /// `matched_pop`, which then cancels exactly this override.
    pub fn push(&mut self, grob_property_path: Value, new_value: Value) -> R {
        if !self.create()? {
            return Ok(Value::NIL);
        }
        let props = self.props.expect("grob properties");
        let symbol = grob_property_path.car()?;
        let rest = grob_property_path.cdr()?;
        if rest.is_pair() {
            let (checked_sym, _) = type_check_assignment(symbol, nested_create_alist(rest, new_value), sym!("backend-type?"))?;
            if checked_sym.is_symbol() {
                if checked_sym == symbol {
                    let cell = Value::cons(grob_property_path, new_value);
                    props.alist.set(Value::cons(cell, props.alist.get()));
                    props.nested.set(props.nested.get() + 1);
                    return Ok(cell);
                }
                warn::programming_error("deprecation not supported in this case", "");
            }
            return Ok(Value::NIL);
        }
        // It is tempting to replace the head of the list if it is the same
        // property, but the old entry is needed for a later \revert.
        let (symbol, new_value) = type_check_assignment(symbol, new_value, sym!("backend-type?"))?;
        if symbol.is_symbol() {
            let cell = Value::cons(symbol, new_value);
            props.alist.set(Value::cons(cell, props.alist.get()));
            return Ok(cell);
        }
        Ok(Value::NIL)
    }

    pub fn temporary_override(&mut self, grob_property_path: Value, new_value: Value) -> R {
        let cell = self.push(grob_property_path, new_value)?;
        let Some(c) = cell.as_pair() else { return Ok(cell) };
        let props = self.props.expect("grob properties");
        if c.car().is_symbol() {
            props.nested.set(props.nested.get() + 1);
        }
        let cell = Value::cons(Value::TRUE, cell);
        props.alist.set(Value::cons(cell, props.alist.get().cdr()?));
        Ok(cell)
    }

    pub fn temporary_revert(&mut self, grob_property_path: Value) -> R {
        if !self.check() {
            return Ok(Value::NIL);
        }
        let props = self.props.expect("grob properties");
        let current_alist = props.alist.get();
        let daddy = props.based_on.get();
        let Some(path) = grob_property_path.as_pair().filter(|p| p.car().is_symbol()) else {
            warn::programming_error("Grob property path should be list of symbols.", "");
            return Ok(Value::NIL);
        };
        let tail = if path.cdr().is_pair() {
            match assoc_tail(grob_property_path, current_alist, daddy) {
                Some(t) => t,
                None => return Ok(Value::NIL),
            }
        } else {
            match assq_tail(path.car(), current_alist, daddy) {
                Some(t) => {
                    props.nested.set(props.nested.get() + 1);
                    t
                }
                None => return Ok(Value::NIL),
            }
        };
        let cell = Value::cons(Value::FALSE, tail.car()?);
        props.alist.set(partial_list_copy(current_alist, tail, Value::cons(cell, tail.cdr()?)));
        Ok(cell)
    }

    /// Cancels the override or revert that `cell` stands for.
    pub fn matched_pop(&mut self, cell: Value) {
        let Some(c) = cell.as_pair() else { return };
        if !self.check() {
            return;
        }
        let props = self.props.expect("grob properties");
        let current_alist = props.alist.get();
        let daddy = props.based_on.get();
        let mut p = current_alist;
        while p != daddy {
            let Some(pp) = p.as_pair() else { return };
            if pp.car() == cell {
                let key = c.car();
                if key.is_false() {
                    // A temporary revert: put the original entry back.
                    let original = c.cdr();
                    if original.as_pair().is_some_and(|o| o.car().is_symbol()) {
                        props.nested.set(props.nested.get() - 1);
                    }
                    props.alist.set(partial_list_copy(current_alist, p, Value::cons(original, pp.cdr())));
                    return;
                }
                if !key.is_symbol() {
                    props.nested.set(props.nested.get() - 1);
                }
                props.alist.set(partial_list_copy(current_alist, p, pp.cdr()));
                return;
            }
            p = pp.cdr();
        }
    }

    /// Reverts the property given by `grob_property_path`.
    pub fn pop(&mut self, grob_property_path: Value) -> R<()> {
        if !self.check() {
            return Ok(());
        }
        let props = self.props.expect("grob properties");
        let mut current_alist = props.alist.get();
        let daddy = props.based_on.get();
        let Some(path) = grob_property_path.as_pair().filter(|p| p.car().is_symbol()) else {
            warn::programming_error("Grob property path should be list of symbols.", "");
            return Ok(());
        };
        if path.cdr().is_pair() {
            let old_alist = current_alist;
            current_alist = evict_from_alist(grob_property_path, current_alist, daddy);
            if old_alist == current_alist {
                return Ok(());
            }
            props.nested.set(props.nested.get() - 1);
        } else {
            current_alist = evict_from_alist(path.car(), current_alist, daddy);
        }
        if current_alist == daddy {
            debug_assert_eq!(props.nested.get(), 0);
            self.props = None;
            return self.context.unset_property(self.symbol);
        }
        props.alist.set(current_alist);
        Ok(())
    }

    /// Pushes `value`, or pops if there is none.
    pub fn pushpop(&mut self, path: Value, value: Option<Value>) -> R<()> {
        match value {
            Some(v) => self.push(path, v).map(|_| ()),
            None => self.pop(path),
        }
    }

    /// The property alist for the grob, brought up to date with the
    /// alists of the enclosing contexts.
    pub fn updated(&mut self) -> R {
        let where_ = self.find();
        let Some(props) = where_.props else { return Ok(Value::NIL) };
        let daddy_props = match where_.context.get_parent() {
            Some(dad) => GrobPropertyInfo::new(dad, self.symbol).updated()?,
            None => Value::NIL,
        };
        let based_on = props.based_on.get();
        let mut alist = props.alist.get();
        if based_on != daddy_props {
            props.based_on.set(daddy_props);
            alist = partial_list_copy(alist, based_on, daddy_props);
            props.alist.set(alist);
        }
        if props.cooked_from.get() == alist {
            return Ok(props.cooked.get());
        }
        props.cooked_from.set(alist);
        props.cooked.set(nalist_to_alist(alist, props.nested.get())?);
        Ok(props.cooked.get())
    }
}

/// A push or pop of a single (non-nested) grob property.
pub fn execute_pushpop_property(context: &'static Context, grob: Value, grob_property: Value, new_value: Option<Value>) -> R<()> {
    GrobPropertyInfo::new(context, grob).pushpop(Value::list(&[grob_property]), new_value)
}

/// Applies property operations, as collected from a context definition
/// or `\with`, in list order.
pub fn apply_property_operations(tg: &'static Context, pre_init_ops: Value) -> R<()> {
    for entry in pre_init_ops.iter() {
        let op = entry.car()?;
        let entry = entry.cdr()?;
        if op == sym!("push") {
            let context_prop = entry.car()?;
            let val = entry.cdr()?.car()?;
            let grob_prop_path = entry.cdr()?.cdr()?;
            GrobPropertyInfo::new(tg, context_prop).push(grob_prop_path, val)?;
        } else if op == sym!("pop") {
            GrobPropertyInfo::new(tg, entry.car()?).pop(entry.cdr()?)?;
        } else if op == sym!("assign") {
            tg.set_property(entry.car()?, entry.cdr()?.car()?)?;
        } else if op == sym!("apply") {
            let mut args = vec![tg.value()];
            args.extend(entry.cdr()?.iter());
            apply(entry.car()?, &args)?;
        } else if op == sym!("unset") {
            tg.unset_property(entry.car()?)?;
        }
    }
    Ok(())
}

pub(crate) fn init() {
    prim!("ly:make-grob-properties", 1, 0, false, |a| {
        assert_type(a[0].is_list(), "ly_make_grob_properties", 1, a[0], "list")?;
        Ok(GrobProperties::make(a[0], Value::NIL))
    });
}
