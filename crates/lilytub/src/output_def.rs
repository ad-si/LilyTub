//! Output definitions: `\paper`, `\layout` and `\midi` blocks
//! (lily/output-def.cc).
//!
//! An output definition is a module of settings.  Definitions form a
//! chain: what a `\layout` block does not define is looked up in its
//! parent `\paper` block.

use std::cell::Cell;

use lilytub_scheme::value::Variable;
use lilytub_scheme::{Object, R, Value, intern, module, prim};

use crate::input::Input;
use crate::ly_module;
use crate::scm::{assert_smob, assert_type, to_bool, to_real};
use crate::{smob_predicate, warn};

pub struct OutputDef {
    scope: Value,
    parent: Cell<Option<&'static OutputDef>>,
    pub input_origin: Cell<Input>,
    this: Cell<Value>,
}

impl OutputDef {
    pub fn new() -> &'static OutputDef {
        let value = Value::foreign(OutputDef {
            scope: ly_module::make_module(),
            parent: Cell::new(None),
            input_origin: Cell::new(Input::default()),
            this: Cell::new(Value::FALSE),
        });
        let def = value.downcast::<OutputDef>().expect("output definition");
        def.this.set(value);
        def
    }

    /// Copies the settings (but not the parent link).
    pub fn clone_def(&self) -> &'static OutputDef {
        let copy = OutputDef::new();
        copy.input_origin.set(self.input_origin.get());
        ly_module::module_copy(copy.scope, self.scope);
        copy
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn scope(&self) -> Value {
        self.scope
    }

    pub fn parent(&self) -> Option<&'static OutputDef> {
        self.parent.get()
    }

    pub fn set_parent(&self, parent: Option<&'static OutputDef>) {
        self.parent.set(parent);
    }

    /// Looks a variable up here and then in the parents; `None` if unset.
    pub fn lookup_variable(&self, sym: Value) -> Option<Value> {
        if let Some(var) = module::module_variable(self.scope, sym).and_then(|v| v.get::<Variable>()) {
            let value = var.value.get();
            if !value.is_undefined() {
                return Some(value);
            }
        }
        self.parent.get().and_then(|p| p.lookup_variable(sym))
    }

    pub fn c_variable(&self, name: &str) -> Option<Value> {
        self.lookup_variable(intern(name))
    }

    pub fn set_variable(&self, sym: Value, val: Value) {
        module::module_define(self.scope, sym, val);
    }

    /// `from_scm<double>` of the variable: an error if it is unset or not
    /// a real number.
    pub fn get_dimension(&self, sym: Value) -> R<f64> {
        crate::layout::staff_symbol_referencer::scm_to_double(self.lookup_variable(sym).unwrap_or(Value::UNDEFINED))
    }

    /// Derives consistent values for the margins and the line width from
    /// whichever of them the user set.
    pub fn normalize(&self) {
        let real = |v: Value| to_real(v, 0.0);
        let twosided = self.c_variable("two-sided").is_some_and(to_bool);
        let pick = |two: &str, one: &str| if twosided { self.c_variable(two) } else { self.c_variable(one) };
        let left_default = pick("outer-margin-default-scaled", "left-margin-default-scaled");
        let scm_left = pick("outer-margin", "left-margin");
        let right_default = pick("inner-margin-default-scaled", "right-margin-default-scaled");
        let scm_right = pick("inner-margin", "right-margin");
        let (Some(paper_width), Some(left_default), Some(right_default)) = (self.c_variable("paper-width"), left_default, right_default)
        else {
            warn::programming_error("called normalize () on paper with missing settings", "");
            return;
        };
        let (paper_width, left_default, right_default) = (real(paper_width), real(left_default), real(right_default));
        let line_width_default = paper_width - left_default - right_default;
        let binding_offset = if twosided { self.c_variable("binding-offset").map_or(0.0, real) } else { 0.0 };

        let (mut line_width, mut left_margin, mut right_margin);
        match self.c_variable("line-width") {
            None => {
                left_margin = scm_left.map_or(left_default, real);
                right_margin = scm_right.map_or(right_default, real) + binding_offset;
                line_width = paper_width - left_margin - right_margin;
            }
            Some(lw) => {
                line_width = real(lw);
                match (scm_left, scm_right) {
                    (None, None) => {
                        left_margin = (paper_width - line_width) / 2.0;
                        right_margin = left_margin;
                    }
                    (None, Some(r)) => {
                        right_margin = real(r) + binding_offset;
                        left_margin = paper_width - line_width - right_margin;
                    }
                    (Some(l), r) => {
                        left_margin = real(l);
                        right_margin = r.map_or(paper_width - line_width - left_margin, real) + binding_offset;
                    }
                }
            }
        }
        if self.c_variable("check-consistency").is_some_and(to_bool) {
            if (paper_width - line_width - left_margin - right_margin).abs() > 1e-6 {
                (line_width, left_margin, right_margin) = (line_width_default, left_default, right_default);
                warn::warning("margins do not fit with line-width, setting default values", "");
            } else if left_margin < 0.0 || right_margin < 0.0 {
                (line_width, left_margin, right_margin) = (line_width_default, left_default, right_default);
                warn::warning("systems run off the page due to improper paper settings, setting default values", "");
            }
        }
        self.set_variable(intern("left-margin"), Value::real(left_margin));
        self.set_variable(intern("right-margin"), Value::real(right_margin));
        self.set_variable(intern("line-width"), Value::real(line_width));
    }
}

impl Object for OutputDef {
    fn type_name(&self) -> &'static str {
        "Output_def"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str("#< Output_def>");
    }
}

/// `line_dimension_interval`: the indent and the line width of line `n`.
pub fn line_dimension_interval(def: &OutputDef, n: usize) -> R<crate::geometry::Interval> {
    let lw = def.get_dimension(intern("line-width"))?;
    let ind = if n != 0 { def.get_dimension(intern("short-indent"))? } else { def.get_dimension(intern("indent"))? };
    Ok(crate::geometry::Interval::new(ind, lw))
}

pub fn as_output_def(v: Value) -> Option<&'static OutputDef> {
    v.downcast::<OutputDef>()
}

fn def_arg(subr: &str, v: Value) -> R<&'static OutputDef> {
    assert_smob::<OutputDef>(subr, 1, v, "Output_def")
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

pub(crate) fn init() {
    smob_predicate!("ly:output-def?", OutputDef);
    prim!("ly:make-output-def", 0, 0, false, |_| Ok(OutputDef::new().value()));
    prim!("ly:output-def-lookup", 2, 1, false, |a| {
        let def = def_arg("ly_output_def_lookup", a[0])?;
        assert_type(a[1].is_symbol(), "ly_output_def_lookup", 2, a[1], "symbol")?;
        Ok(def.lookup_variable(a[1]).unwrap_or_else(|| optional(a, 2).unwrap_or(Value::NIL)))
    });
    prim!("ly:output-def-scope", 1, 0, false, |a| Ok(def_arg("ly_output_def_scope", a[0])?.scope()));
    prim!("ly:output-def-parent", 1, 1, false, |a| {
        let def = def_arg("ly_output_def_parent", a[0])?;
        Ok(match def.parent() {
            Some(p) => p.value(),
            None => optional(a, 1).unwrap_or(Value::NIL),
        })
    });
    prim!("ly:output-def-set-variable!", 3, 0, false, |a| {
        let def = def_arg("ly_output_def_set_variable_x", a[0])?;
        assert_type(a[1].is_symbol(), "ly_output_def_set_variable_x", 2, a[1], "symbol")?;
        def.set_variable(a[1], a[2]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:output-def-clone", 1, 0, false, |a| Ok(def_arg("ly_output_def_clone", a[0])?.clone_def().value()));
    prim!("ly:paper-get-number", 2, 0, false, |a| {
        let def = def_arg("ly_paper_get_number", a[0])?;
        Ok(Value::real(def.get_dimension(a[1])?))
    });
}
