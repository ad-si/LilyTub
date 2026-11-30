//! Writing stencils to an output port through backend callbacks
//! (lily/paper-outputter.cc, lily/paper-outputter-scheme.cc,
//! lily/stencil-interpret.cc).

use lilytub_scheme::hashtable::{self, Mode};
use lilytub_scheme::prims::list::cxr;
use lilytub_scheme::{Object, R, Value, apply, module, prim, sym};

use crate::geometry::{Axis, Offset};
use crate::scm::{assert_smob, assert_type, to_real};
use crate::stencil::Stencil;
use crate::warn;

/// Walks a stencil expression, calling `output` with each drawing
/// primitive preceded by the commands that set up its position, color,
/// rotation and so on.
pub fn interpret_stencil_expression(expr: Value, output: &mut dyn FnMut(Value) -> R, o: Offset) -> R<()> {
    let mut expr = expr;
    let mut o = o;
    loop {
        let Some(p) = expr.as_pair() else { return Ok(()) };
        let head = p.car();
        let second = || p.cdr().car();
        let third = || p.cdr().cdr()?.car();
        if head == sym!("delay-stencil-evaluation") {
            let forced = apply(module::core_ref("force"), &[second()?])?;
            return interpret_stencil_expression(forced, output, o);
        }
        if head == sym!("footnote") {
            return Ok(());
        }
        if head == sym!("translate-stencil") {
            o += Offset::from_value(second()?);
            expr = third()?;
        } else if head == sym!("combine-stencil") {
            for x in p.cdr().iter() {
                interpret_stencil_expression(x, output, o)?;
            }
            return Ok(());
        } else if head == sym!("grob-cause") {
            output(Value::list(&[head, o.to_value(), second()?]))?;
            interpret_stencil_expression(third()?, output, o)?;
            output(Value::list(&[sym!("no-origin")]))?;
            return Ok(());
        } else if head == sym!("color") {
            let color = second()?;
            let r = color.car()?;
            let g = cxr("ad", "cadr", color)?;
            let b = cxr("add", "caddr", color)?;
            let a = cxr("addd", "cadddr", color)?;
            output(Value::list(&[sym!("setcolor"), r, g, b, a]))?;
            interpret_stencil_expression(third()?, output, o)?;
            output(Value::list(&[sym!("resetcolor")]))?;
            return Ok(());
        } else if head == sym!("output-attributes") {
            output(Value::list(&[sym!("start-group-node"), second()?]))?;
            interpret_stencil_expression(third()?, output, o)?;
            output(Value::list(&[sym!("end-group-node")]))?;
            return Ok(());
        } else if head == sym!("rotate-stencil") {
            let args = second()?;
            let angle = args.car()?;
            let center = args.cdr()?.car()?;
            let tmp = o + if crate::geometry::is_number_pair(center) { Offset::from_value(center) } else { Offset::new(0.0, 0.0) };
            let (x, y) = (Value::real(tmp[Axis::X]), Value::real(tmp[Axis::Y]));
            output(Value::list(&[sym!("setrotation"), angle, x, y]))?;
            interpret_stencil_expression(third()?, output, o)?;
            output(Value::list(&[sym!("resetrotation"), angle, x, y]))?;
            return Ok(());
        } else if head == sym!("scale-stencil") {
            let args = second()?;
            let (x_scale, y_scale) = (args.car()?, args.cdr()?.car()?);
            let unscaled = Offset::new(o[Axis::X] / to_real(x_scale, 0.0), o[Axis::Y] / to_real(y_scale, 0.0));
            output(Value::list(&[sym!("setscale"), x_scale, y_scale]))?;
            interpret_stencil_expression(third()?, output, unscaled)?;
            output(Value::list(&[sym!("resetscale")]))?;
            return Ok(());
        } else if head == sym!("with-outline") {
            expr = third()?;
        } else {
            output(Value::list(&[sym!("settranslation"), Value::real(o[Axis::X]), Value::real(o[Axis::Y])]))?;
            let result = output(expr)?;
            output(Value::list(&[sym!("resettranslation")]))?;
            // A backend that cannot print a UTF-8 string falls back on
            // the alternative stencil stored with it.
            if result.is_false() && head == sym!("utf-8-string") {
                expr = p.cdr().cdr()?.cdr()?.car()?;
                continue;
            }
            return Ok(());
        }
    }
}

pub struct PaperOutputter {
    file: Value,
    /// Hash table: stencil command -> procedure taking its arguments.
    callback_tab: Value,
    /// Procedure taking a whole expression, for commands without entry.
    default_callback: Value,
    started: std::time::Instant,
}

impl Object for PaperOutputter {
    fn type_name(&self) -> &'static str {
        "Paper_outputter"
    }
}

impl PaperOutputter {
    pub fn new(port: Value, alist: Value, default_callback: Value) -> Value {
        let callback_tab = hashtable::make_table();
        for entry in alist.iter() {
            if let Some(e) = entry.as_pair() {
                hashtable::table_set(callback_tab, e.car(), e.cdr(), Mode::Eq);
            }
        }
        let default_callback = if default_callback.is_procedure() { default_callback } else { Value::FALSE };
        Value::foreign(PaperOutputter { file: port, callback_tab, default_callback, started: std::time::Instant::now() })
    }

    pub fn file(&self) -> Value {
        self.file
    }

    pub fn dump_string(&self, s: Value) -> R {
        apply(module::core_ref("display"), &[s, self.file])
    }

    /// Runs the callback for a stencil command and writes what it returns
    /// (a string or a bytevector) to the port.
    pub fn output_scheme(&self, expr: Value) -> R {
        let head = expr.car()?;
        let callback = hashtable::table_ref(self.callback_tab, head, Mode::Eq).unwrap_or(Value::FALSE);
        let mut result = Value::FALSE;
        if callback.is_true() {
            result = apply(callback, &expr.cdr()?.list_to_vec().unwrap_or_default())?;
        } else if self.default_callback.is_true() {
            result = apply(self.default_callback, &[expr])?;
        }
        if result.is_string() {
            self.dump_string(result)?;
        } else if lilytub_scheme::bytevector::as_bytevector(result).is_some() {
            apply(module::core_ref("put-bytevector"), &[self.file, result])?;
        }
        Ok(result)
    }

    pub fn output_stencil(&self, stil: &Stencil) -> R<()> {
        interpret_stencil_expression(stil.expr(), &mut |expr| self.output_scheme(expr), Offset::new(0.0, 0.0))
    }

    pub fn close(&self) -> R<()> {
        if lilytub_scheme::port::as_port(self.file).is_some() {
            apply(module::core_ref("close-port"), &[self.file])?;
        }
        warn::debug_output(&format!("Paper_outputter elapsed time: {:.2} seconds", self.started.elapsed().as_secs_f64()), true, "");
        Ok(())
    }
}

fn outputter_arg(subr: &str, v: Value) -> R<&'static PaperOutputter> {
    assert_smob::<PaperOutputter>(subr, 1, v, "Paper_outputter")
}

pub(crate) fn init() {
    prim!("ly:make-paper-outputter", 2, 1, false, |a| {
        assert_type(lilytub_scheme::port::as_port(a[0]).is_some(), "ly_make_paper_outputter", 1, a[0], "port")?;
        assert_type(a[1].is_nil() || a[1].is_pair(), "ly_make_paper_outputter", 2, a[1], "list")?;
        let default_callback = a.get(2).copied().filter(|v| !v.is_undefined());
        if let Some(cb) = default_callback {
            assert_type(cb.is_procedure(), "ly_make_paper_outputter", 3, cb, "procedure")?;
        }
        Ok(PaperOutputter::new(a[0], a[1], default_callback.unwrap_or(Value::FALSE)))
    });
    prim!("ly:outputter-dump-stencil", 2, 0, false, |a| {
        let po = outputter_arg("ly_outputter_dump_stencil", a[0])?;
        let st = assert_smob::<Stencil>("ly_outputter_dump_stencil", 2, a[1], "Stencil")?;
        po.output_stencil(st)?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:outputter-dump-string", 2, 0, false, |a| {
        let po = outputter_arg("ly_outputter_dump_string", a[0])?;
        assert_type(a[1].is_string(), "ly_outputter_dump_string", 2, a[1], "string")?;
        po.dump_string(a[1])
    });
    prim!("ly:outputter-port", 1, 0, false, |a| Ok(outputter_arg("ly_outputter_port", a[0])?.file()));
    prim!("ly:outputter-close", 1, 0, false, |a| {
        outputter_arg("ly_outputter_close", a[0])?.close()?;
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:outputter-output-scheme", 2, 0, false, |a| {
        outputter_arg("ly_outputter_output_scheme", a[0])?.output_scheme(a[1])?;
        Ok(Value::UNSPECIFIED)
    });
}
