//! `\score` blocks (lily/score.cc).

use std::cell::{Cell, RefCell};

use lilypot_scheme::{Object, R, Value, prim, sym};

use crate::input::Input;
use crate::ly_module;
use crate::output_def::OutputDef;
use crate::prob::{as_music, music_arg};
use crate::scm::{assert_smob, to_bool, type_error};
use crate::smob_predicate;

pub struct Score {
    music: Cell<Value>,
    input_location: Cell<Input>,
    header: Cell<Value>,
    pub defs: RefCell<Vec<&'static OutputDef>>,
    pub error_found: Cell<bool>,
    this: Cell<Value>,
}

impl Score {
    pub fn new() -> &'static Score {
        let value = Value::foreign(Score {
            music: Cell::new(Value::NIL),
            input_location: Cell::new(Input::default()),
            header: Cell::new(Value::NIL),
            defs: RefCell::new(Vec::new()),
            error_found: Cell::new(false),
            this: Cell::new(Value::FALSE),
        });
        let score = value.downcast::<Score>().expect("score");
        score.this.set(value);
        score
    }

    pub fn clone_score(&self) -> &'static Score {
        let copy = Score::new();
        copy.error_found.set(self.error_found.get());
        copy.input_location.set(self.input_location.get());
        if let Some(m) = as_music(self.music.get()) {
            copy.music.set(m.clone_prob());
        }
        *copy.defs.borrow_mut() = self.defs.borrow().iter().map(|d| d.clone_def()).collect();
        let header = ly_module::make_module();
        if ly_module::is_module(self.header.get()) {
            ly_module::module_copy(header, self.header.get());
        }
        copy.header.set(header);
        copy
    }

    pub fn value(&self) -> Value {
        self.this.get()
    }

    pub fn origin(&self) -> Input {
        self.input_location.get()
    }

    pub fn set_origin(&self, input: Input) {
        self.input_location.set(input);
    }

    pub fn music(&self) -> Value {
        self.music.get()
    }

    pub fn set_music(&self, music: Value) {
        if let (Some(previous), Some(new)) = (as_music(self.music.get()), as_music(music)) {
            new.origin().non_fatal_error("already have music in score");
            previous.origin().non_fatal_error("this is the previous music");
        }
        if let Some(m) = as_music(music)
            && to_bool(m.get_property(sym!("error-found")))
        {
            m.origin().non_fatal_error("errors found, ignoring music expression");
            self.error_found.set(true);
        }
        self.music.set(if self.error_found.get() { Value::NIL } else { music });
    }

    /// Interprets the music once per output definition (or with
    /// `default_def` if the score has none) and returns the list of
    /// `Music_output` objects.  `layoutbook`, if given, is scaled already.
    pub fn book_rendering(&self, layoutbook: Option<&'static OutputDef>, default_def: &'static OutputDef) -> R {
        if self.error_found.get() {
            return Ok(Value::NIL);
        }
        let mut scale = 1.0;
        if let Some(book) = layoutbook
            && book.c_variable("output-def-kind") == Some(sym!("paper"))
        {
            scale = crate::scm::to_real(book.c_variable("output-scale").unwrap_or(Value::UNDEFINED), 0.0);
        }
        let defs: Vec<&'static OutputDef> = self.defs.borrow().clone();
        let defs = if defs.is_empty() { vec![default_def] } else { defs };
        let Some(music) = as_music(self.music.get()) else {
            return type_error("ly_run_translator", 1, self.music.get(), "Music");
        };
        let mut outputs = Vec::new();
        for def in defs {
            let kind = def.c_variable("output-def-kind").unwrap_or(Value::UNDEFINED);
            let _slice = crate::time_tracer::log_scope(kind.symbol_name().unwrap_or(""));
            let mut scaled = def;
            if kind == sym!("layout") {
                scaled = crate::paper_book::scale_output_def(def, scale)?;
                scaled.set_parent(layoutbook);
            }
            // TODO upstream: fix or junk --no-layout.
            if let Some(context) = crate::context::run_translator(music, scaled)? {
                let output = context.get_output();
                crate::music_output::process(output)?;
                outputs.push(output);
            }
        }
        Ok(Value::list(&outputs))
    }

    pub fn add_output_def(&self, def: &'static OutputDef) {
        self.defs.borrow_mut().push(def);
    }

    pub fn header(&self) -> Value {
        self.header.get()
    }

    pub fn set_header(&self, module: Value) {
        self.header.set(module);
    }
}

impl Object for Score {
    fn type_name(&self) -> &'static str {
        "Score"
    }
}

pub fn as_score(v: Value) -> Option<&'static Score> {
    v.downcast::<Score>()
}

fn score_arg(subr: &str, v: Value) -> R<&'static Score> {
    assert_smob::<Score>(subr, 1, v, "Score")
}

pub(crate) fn init() {
    smob_predicate!("ly:score?", Score);
    prim!("ly:make-score", 1, 0, false, |a| {
        music_arg("ly_make_score", 1, a[0])?;
        let score = Score::new();
        score.set_music(a[0]);
        Ok(score.value())
    });
    prim!("ly:score-output-defs", 1, 0, false, |a| {
        let score = score_arg("ly_score_output_defs", a[0])?;
        Ok(Value::list(&score.defs.borrow().iter().map(|d| d.value()).collect::<Vec<_>>()))
    });
    prim!("ly:score-add-output-def!", 2, 0, false, |a| {
        let score = score_arg("ly_score_add_output_def_x", a[0])?;
        let def = assert_smob::<OutputDef>("ly_score_add_output_def_x", 2, a[1], "Output_def")?;
        score.add_output_def(def);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:score-header", 1, 0, false, |a| Ok(score_arg("ly_score_header", a[0])?.header()));
    prim!("ly:score-set-header!", 2, 0, false, |a| {
        let score = score_arg("ly_score_set_header_x", a[0])?;
        if !ly_module::is_module(a[1]) {
            return type_error("ly_score_set_header_x", 2, a[1], "module");
        }
        score.set_header(a[1]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:score-music", 1, 0, false, |a| Ok(score_arg("ly_score_music", a[0])?.music()));
    prim!("ly:score-embedded-format", 2, 0, false, |a| {
        let sc = score_arg("ly_score_embedded_format", a[0])?;
        let od = assert_smob::<OutputDef>("ly_score_embedded_format", 2, a[1], "Output_def")?;
        if sc.error_found.get() {
            return Ok(Value::NIL);
        }
        // UGR, FIXME upstream: these are default \layout blocks again.
        let score_def = sc.defs.borrow().iter().copied().find(|d| d.c_variable("output-def-kind") == Some(sym!("layout")));
        let Some(score_def) = score_def else { return Ok(Value::FALSE) };
        // A layout that was cloned has been scaled already.
        let score_def = if to_bool(score_def.c_variable("cloned").unwrap_or(Value::FALSE)) {
            score_def.clone_def()
        } else {
            crate::paper_book::scale_output_def(score_def, crate::paper_book::output_scale(od))?
        };
        score_def.set_parent(Some(od));
        let music = music_arg("ly_run_translator", 1, sc.music())?;
        match crate::context::run_translator(music, score_def)? {
            Some(context) => {
                let output = context.get_output();
                crate::music_output::process(output)?;
                Ok(output)
            }
            None => type_error("ly_format_output", 1, Value::FALSE, "Global_context"),
        }
    });
    prim!("ly:score-error?", 1, 0, false, |a| Ok(Value::bool(score_arg("ly_score_error_p", a[0])?.error_found.get())));
}
