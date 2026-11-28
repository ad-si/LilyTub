//! The `ly:grob-...` procedures (lily/grob-scheme.cc).

use lilytub_scheme::prims::control::make_procedure_with_setter;
use lilytub_scheme::{R, Value, defvar, error, number, prim, sym};

use crate::general::assq;
use crate::geometry::Axis;
use crate::lily;
use crate::output_def::OutputDef;
use crate::scm::{assert_smob, assert_type, type_error};
use crate::type_check::type_check_assignment;
use crate::unpure_pure::UnpurePureContainer;

use super::grob_array::GrobArray;
use super::property::scm_to_vsize;
use super::{
    Grob, Item, PaperColumn, Spanner, System, chain_callback, common_refpoint_of_array, robust_relative_extent, set_nested_property,
    vsize_to_scm,
};

fn grob_arg(subr: &str, pos: usize, v: Value) -> R<&'static Grob> {
    assert_smob::<Grob>(subr, pos, v, "Grob")
}

fn symbol_arg(subr: &str, pos: usize, v: Value) -> R<Value> {
    assert_type(v.is_symbol(), subr, pos, v, "symbol")?;
    Ok(v)
}

fn axis_arg(subr: &str, pos: usize, v: Value) -> R<Axis> {
    match Axis::from_value(v) {
        Some(a) => Ok(a),
        None => type_error(subr, pos, v, "axis"),
    }
}

fn optional(a: &[Value], i: usize) -> Option<Value> {
    a.get(i).copied().filter(|v| !v.is_undefined())
}

/// `is_scm<vsize>`: an exact integer from 0 up to the largest `vsize`.
fn is_vsize(v: Value) -> bool {
    number::is_exact_integer(v) && scm_to_vsize(v).is_ok()
}

fn grob_set_property_x(a: &[Value]) -> R {
    const SUBR: &str = "ly_grob_set_property_x";
    let sc = grob_arg(SUBR, 1, a[0])?;
    symbol_arg(SUBR, 2, a[1])?;

    let (sym, val) = type_check_assignment(a[1], a[2], sym!("backend-type?"))?;
    if sym.is_symbol() {
        sc.set_property(sym, val)?;
    }
    Ok(Value::UNSPECIFIED)
}

// The C++ functions should check this too (upstream issue 6149).
fn check_refp(grob: &Grob, refp: &Grob, a: Axis, function: &str) -> R<()> {
    if !grob.has_in_ancestry(Some(refp), a) {
        return error::misc(
            function,
            "grob ~a is an invalid refpoint for ~a on ~a axis.\nThe refpoint should be an ancestor (direct or indirect) of the grob.",
            &[Value::string(refp.name()), Value::string(grob.name()), Value::str(if a == Axis::X { "X" } else { "Y" })],
        );
    }
    Ok(())
}

/// Makes a grob the way `Engraver::internal_make_grob` does for
/// `ly:engraver-make-grob`, minus the engraver: the class is the single
/// element of `meta.classes` in the property alist `props`.
pub(super) fn make_grob_from_alist(props: Value) -> R<&'static Grob> {
    let meta = assq(sym!("meta"), props).and_then(|h| h.as_pair()).map_or(Value::NIL, |p| p.cdr());
    let classes = assq(sym!("classes"), meta).and_then(|h| h.as_pair()).map_or(Value::NIL, |p| p.cdr());
    let Some(classes_pair) = classes.as_pair() else {
        return error::misc("lilytub:make-grob", "meta.classes must be non-empty list, found ~s", &[classes]);
    };
    if !classes_pair.cdr().is_nil() {
        return error::misc(
            "lilytub:make-grob",
            "must have only one element in meta.classes to create a grob without specifying the class",
            &[],
        );
    }
    let klass = classes_pair.car();
    if klass == sym!("Item") {
        Ok(Item::new(props)?.grob())
    } else if klass == sym!("Paper_column") {
        Ok(PaperColumn::new(props)?.grob())
    } else if klass == sym!("Spanner") {
        Ok(Spanner::new(props)?.grob())
    } else if klass == sym!("System") {
        // Upstream's engravers never make a system this way; the score
        // engraver constructs it directly.
        Ok(System::new(props)?.grob())
    } else {
        error::misc("lilytub:make-grob", "grob class should be 'Item, 'Spanner or 'Paper_column, found ~s", &[klass])
    }
}

/// `lilytub:make-grob`, for tests only, since LilyTub has no engravers
/// yet: `(lilytub:make-grob properties layout)` makes a grob from a
/// property alist, or from the entry of `all-grob-descriptions` with the
/// given name, and gives it `layout` as its layout, which upstream happens
/// when the score engraver typesets the new grob in the system.
fn make_grob_for_tests(a: &[Value]) -> R {
    let props = if a[0].is_symbol() {
        let descriptions = lily!("all-grob-descriptions");
        match assq(a[0], descriptions).and_then(|h| h.as_pair()) {
            Some(entry) if entry.cdr().is_pair() => entry.cdr(),
            _ => return error::misc("lilytub:make-grob", "No grob definition found for `~a'.", &[a[0]]),
        }
    } else {
        a[0]
    };
    let layout = assert_smob::<OutputDef>("lilytub:make-grob", 2, a[1], "Output_def")?;
    let grob = make_grob_from_alist(props)?;
    grob.set_layout(Some(layout));
    Ok(grob.self_scm())
}

pub(crate) fn init() {
    crate::smob_predicate!("ly:grob?", Grob);

    prim!("ly:grob-property-data", 2, 0, false, |a| {
        let sc = grob_arg("ly_grob_property_data", 1, a[0])?;
        symbol_arg("ly_grob_property_data", 2, a[1])?;
        Ok(sc.get_property_data(a[1]))
    });
    let set_property = prim!("ly:grob-set-property!", 3, 0, false, grob_set_property_x);
    let get_property = prim!("ly:grob-property", 2, 1, false, |a| {
        let sc = grob_arg("ly_grob_property", 1, a[0])?;
        symbol_arg("ly_grob_property", 2, a[1])?;
        let val = optional(a, 2).unwrap_or(Value::NIL);

        let retval = sc.get_property(a[1])?;
        Ok(if retval.is_nil() { val } else { retval })
    });
    defvar("ly:grob-property", make_procedure_with_setter(get_property, set_property));
    prim!("ly:grob-set-nested-property!", 3, 0, false, |a| {
        let sc = grob_arg("ly_grob_set_nested_property_x", 1, a[0])?;
        let symlist = a[1];

        let mut type_ok = symlist.is_pair();
        let mut s = symlist;
        while let Some(p) = s.as_pair() {
            if !type_ok {
                break;
            }
            type_ok &= p.car().is_symbol();
            s = p.cdr();
        }

        if !type_ok {
            // Upstream reports the name of the C++ function here.
            return error::wrong_type_expecting("ly_grob_set_nested_property_x", 2, "list of symbols", symlist);
        }

        if symlist.cdr()?.is_pair() {
            set_nested_property(sc, symlist, a[2])?;
        } else {
            grob_set_property_x(&[a[0], symlist.car()?, a[2]])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:grob-pure-property", 4, 1, false, |a| {
        const SUBR: &str = "ly_grob_pure_property";
        let sc = grob_arg(SUBR, 1, a[0])?;
        symbol_arg(SUBR, 2, a[1])?;
        assert_type(number::is_integer(a[2]), SUBR, 3, a[2], "integer")?;
        assert_type(number::is_integer(a[3]), SUBR, 4, a[3], "integer")?;
        let val = optional(a, 4).unwrap_or(Value::NIL);

        // C++ leaves the order of the two conversions open.
        let beg = scm_to_vsize(a[2])?;
        let end = scm_to_vsize(a[3])?;
        let retval = sc.get_pure_property(a[1], beg, end)?;
        Ok(if retval.is_nil() { val } else { retval })
    });
    prim!("ly:grob-pure-height", 4, 1, false, |a| {
        const SUBR: &str = "ly_grob_pure_height";
        let sc = grob_arg(SUBR, 1, a[0])?;
        let refp = grob_arg(SUBR, 2, a[1])?;
        assert_type(number::is_integer(a[2]), SUBR, 3, a[2], "integer")?;
        assert_type(number::is_integer(a[3]), SUBR, 4, a[3], "integer")?;

        // The optional fifth argument is accepted and never used.
        let beg = scm_to_vsize(a[2])?;
        let end = scm_to_vsize(a[3])?;
        Ok(sc.pure_y_extent(Some(refp), beg, end)?.to_value())
    });
    prim!("ly:grob-interfaces", 1, 0, false, |a| Ok(grob_arg("ly_grob_interfaces", 1, a[0])?.interfaces()));
    let set_object = prim!("ly:grob-set-object!", 3, 0, false, |a| {
        let sc = grob_arg("ly_grob_set_object_x", 1, a[0])?;
        symbol_arg("ly_grob_set_object_x", 2, a[1])?;

        sc.set_object(a[1], a[2]);
        Ok(Value::UNSPECIFIED)
    });
    let get_object = prim!("ly:grob-object", 2, 1, false, |a| {
        let sc = grob_arg("ly_grob_object", 1, a[0])?;
        symbol_arg("ly_grob_object", 2, a[1])?;

        let object = sc.get_object(a[1])?;
        if object.is_nil() {
            return Ok(optional(a, 2).unwrap_or(Value::NIL));
        }
        Ok(object)
    });
    defvar("ly:grob-object", make_procedure_with_setter(get_object, set_object));
    prim!("ly:grob-layout", 1, 0, false, |a| {
        let sc = grob_arg("ly_grob_layout", 1, a[0])?;
        Ok(sc.layout_or_error()?.value())
    });
    prim!("ly:grob-alist-chain", 1, 1, false, |a| {
        let sc = grob_arg("ly_grob_alist_chain", 1, a[0])?;
        Ok(sc.get_property_alist_chain(optional(a, 1).unwrap_or(Value::NIL)))
    });
    prim!("ly:grob-extent", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_extent";
        let sc = grob_arg(SUBR, 1, a[0])?;
        let refp = grob_arg(SUBR, 2, a[1])?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        check_refp(sc, refp, axis, "ly:grob-extent")?;

        Ok(sc.extent(Some(refp), axis)?.to_value())
    });
    prim!("ly:grob-robust-relative-extent", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_robust_relative_extent";
        let sc = grob_arg(SUBR, 1, a[0])?;
        let refp = grob_arg(SUBR, 2, a[1])?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        check_refp(sc, refp, axis, "ly:grob-robust-relative-extent")?;

        Ok(robust_relative_extent(sc, Some(refp), axis)?.to_value())
    });
    prim!("ly:grob-relative-coordinate", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_relative_coordinate";
        let sc = grob_arg(SUBR, 1, a[0])?;
        let refp = grob_arg(SUBR, 2, a[1])?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        check_refp(sc, refp, axis, "ly:grob-relative-coordinate")?;

        Ok(Value::real(sc.relative_coordinate(Some(refp), axis)?))
    });
    prim!("ly:grob-pure-relative-coordinate", 4, 0, false, |a| {
        const SUBR: &str = "ly_grob_pure_relative_coordinate";
        let g = grob_arg(SUBR, 1, a[0])?;
        let r = grob_arg(SUBR, 2, a[1])?;
        assert_type(is_vsize(a[2]), SUBR, 3, a[2], "integer in [0, 2^64)")?;
        let s = scm_to_vsize(a[2])?;
        assert_type(is_vsize(a[3]), SUBR, 4, a[3], "integer in [0, 2^64)")?;
        let e = scm_to_vsize(a[3])?;
        Ok(Value::real(g.pure_relative_y_coordinate(Some(r), s, e)?))
    });
    let set_parent = prim!("ly:grob-set-parent!", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_set_parent_x";
        let gr = grob_arg(SUBR, 1, a[0])?;
        let axis = axis_arg(SUBR, 2, a[1])?;
        let parent = grob_arg(SUBR, 3, a[2])?;

        gr.set_parent(Some(parent), axis);
        Ok(Value::UNSPECIFIED)
    });
    let get_parent = prim!("ly:grob-parent", 2, 1, false, |a| {
        let sc = grob_arg("ly_grob_parent", 1, a[0])?;
        let axis = axis_arg("ly_grob_parent", 2, a[1])?;

        Ok(match sc.get_parent(axis) {
            Some(par) => par.self_scm(),
            None => optional(a, 2).unwrap_or(Value::NIL),
        })
    });
    defvar("ly:grob-parent", make_procedure_with_setter(get_parent, set_parent));
    prim!("ly:grob-basic-properties", 1, 0, false, |a| Ok(grob_arg("ly_grob_basic_properties", 1, a[0])?.immutable_property_alist()));
    prim!("ly:grob-system", 1, 0, false, |a| {
        let me = grob_arg("ly_grob_system", 1, a[0])?;

        Ok(match me.get_system()? {
            Some(system) => system.self_scm(),
            None => Value::NIL,
        })
    });
    prim!("ly:grob-original", 1, 0, false, |a| {
        let me = grob_arg("ly_grob_original", 1, a[0])?;
        Ok(match me.original() {
            Some(original) => original.self_scm(),
            None => me.self_scm(),
        })
    });
    prim!("ly:grob-suicide!", 1, 0, false, |a| {
        let me = grob_arg("ly_grob_suicide_x", 1, a[0])?;

        me.suicide();
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:grob-translate-axis!", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_translate_axis_x";
        let me = grob_arg(SUBR, 1, a[0])?;
        assert_type(number::is_number(a[1]), SUBR, 2, a[1], "number")?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        let Some(d) = number::to_f64(a[1]) else { return error::wrong_type("", 1, a[1]) };
        me.translate_axis(d, axis);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:grob-common-refpoint", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_common_refpoint";
        let gr = grob_arg(SUBR, 1, a[0])?;
        let o = grob_arg(SUBR, 2, a[1])?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        Ok(match gr.common_refpoint(Some(o), axis) {
            Some(refp) => refp.self_scm(),
            None => Value::FALSE,
        })
    });
    prim!("ly:grob-common-refpoint-of-array", 3, 0, false, |a| {
        const SUBR: &str = "ly_grob_common_refpoint_of_array";
        let gr = grob_arg(SUBR, 1, a[0])?;
        let ga = assert_smob::<GrobArray>(SUBR, 2, a[1], "Grob_array")?;
        let axis = axis_arg(SUBR, 3, a[2])?;

        Ok(match common_refpoint_of_array(&ga.array(), Some(gr), axis) {
            Some(refp) => refp.self_scm(),
            None => Value::FALSE,
        })
    });
    prim!("ly:grob-chain-callback", 3, 0, false, |a| {
        let gr = grob_arg("ly_grob_chain_callback", 1, a[0])?;
        if !(a[1].is_procedure() || a[1].downcast::<UnpurePureContainer>().is_some()) {
            // Upstream reports the name of the C++ function here.
            return error::wrong_type_expecting("ly_grob_chain_callback", 2, "procedure or unpure pure container", a[1]);
        }
        symbol_arg("ly_grob_chain_callback", 3, a[2])?;

        chain_callback(gr, a[1], a[2])?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:grob-vertical<?", 2, 0, false, |a| {
        let ga = grob_arg("ly_grob_vertical_less_p", 1, a[0])?;
        let gb = grob_arg("ly_grob_vertical_less_p", 2, a[1])?;

        Ok(Value::bool(Grob::vertical_less(ga, gb)?))
    });
    prim!("ly:grob-get-vertical-axis-group-index", 1, 0, false, |a| {
        let gr = grob_arg("ly_grob_get_vertical_axis_group_index", 1, a[0])?;

        Ok(Value::int(i64::from(Grob::get_vertical_axis_group_index(gr)?)))
    });
    prim!("ly:grob-spanned-column-rank-interval", 1, 0, false, |a| {
        let gr = grob_arg("ly_grob_spanned_column_rank_interval", 1, a[0])?;

        let iv = gr.spanned_column_rank_interval()?;

        Ok(Value::cons(vsize_to_scm(iv.left), vsize_to_scm(iv.right)))
    });

    prim!("lilytub:make-grob", 2, 0, false, make_grob_for_tests);
    // For tests only, like `lilytub:make-grob`: gives a hand-made paper
    // column the rank that it gets upstream when it is added to a system.
    prim!("lilytub:set-column-rank!", 2, 0, false, |a| {
        let Some(column) = super::PaperColumn::unsmob(a[0]) else {
            return type_error("lilytub:set-column-rank!", 1, a[0], "Paper_column");
        };
        column.set_rank(scm_to_vsize(a[1])?);
        Ok(Value::UNSPECIFIED)
    });
}
