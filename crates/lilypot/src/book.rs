//! `\book` and `\bookpart` blocks, and page markers (lily/book.cc,
//! lily/page-marker.cc).

use std::cell::Cell;

use lilypot_scheme::{Object, R, Value, prim};

use crate::input::Input;
use crate::ly_module;
use crate::output_def::OutputDef;
use crate::paper_book::PaperBook;
use crate::scm::{assert_smob, assert_type, type_error};
use crate::score::{Score, as_score};
use crate::smob_predicate;

/// A page break/turn permission or a label, placed between scores.
pub struct PageMarker {
    /// `page-turn-permission` or `page-break-permission`.
    symbol: Value,
    /// `force`, `allow`, or `()`.
    permission: Value,
    /// A bookmarking label (a symbol).
    label: Value,
}

impl PageMarker {
    pub fn permission_symbol(&self) -> Value {
        self.symbol
    }
    pub fn permission_value(&self) -> Value {
        self.permission
    }
    pub fn label(&self) -> Value {
        self.label
    }
}

impl Object for PageMarker {
    fn type_name(&self) -> &'static str {
        "Page_marker"
    }
}

pub struct Book {
    pub header: Cell<Value>,
    pub paper: Cell<Option<&'static OutputDef>>,
    /// Scores, markup lists and page markers; most recently added first.
    pub scores: Cell<Value>,
    /// Book parts; most recently added first.
    pub bookparts: Cell<Value>,
    input_location: Cell<Input>,
    this: Cell<Value>,
}

impl Book {
    pub fn new() -> &'static Book {
        let value = Value::foreign(Book {
            header: Cell::new(Value::NIL),
            paper: Cell::new(None),
            scores: Cell::new(Value::NIL),
            bookparts: Cell::new(Value::NIL),
            input_location: Cell::new(Input::default()),
            this: Cell::new(Value::FALSE),
        });
        let book = value.downcast::<Book>().expect("book");
        book.this.set(value);
        book
    }

    pub fn clone_book(&self) -> &'static Book {
        let copy = Book::new();
        copy.paper.set(self.paper.get().map(OutputDef::clone_def));
        copy.input_location.set(self.input_location.get());
        let header = ly_module::make_module();
        if ly_module::is_module(self.header.get()) {
            ly_module::module_copy(header, self.header.get());
        }
        copy.header.set(header);
        let scores: Vec<Value> = self
            .scores
            .get()
            .iter()
            .map(|entry| {
                if let Some(score) = as_score(entry) {
                    score.clone_score().value()
                } else if let Some(marker) = entry.downcast::<PageMarker>() {
                    Value::foreign(PageMarker { symbol: marker.symbol, permission: marker.permission, label: marker.label })
                } else {
                    // A markup list.
                    entry
                }
            })
            .collect();
        copy.scores.set(Value::list(&scores));
        let parts: Vec<Value> =
            self.bookparts.get().iter().filter_map(|p| p.downcast::<Book>()).map(|part| part.clone_book().value()).collect();
        copy.bookparts.set(Value::list(&parts));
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

    pub fn add_score(&self, score: Value) {
        self.scores.set(Value::cons(score, self.scores.get()));
    }

    fn set_parent(&self, parent: &Book) {
        let paper = match self.paper.get() {
            Some(p) => p,
            None => {
                let p = OutputDef::new();
                self.paper.set(Some(p));
                p
            }
        };
        paper.set_parent(parent.paper.get());
        // Start from a copy of the parent's header block.
        if ly_module::is_module(parent.header.get()) {
            let header = ly_module::make_module();
            ly_module::module_copy(header, parent.header.get());
            if ly_module::is_module(self.header.get()) {
                ly_module::module_copy(header, self.header.get());
            }
            self.header.set(header);
        }
    }

    /// Scores added before the first explicit `\bookpart` are collected
    /// into a book part of their own.
    pub fn add_scores_to_bookpart(&self) {
        if self.scores.get().is_pair() {
            let part = Book::new();
            part.set_parent(self);
            part.scores.set(self.scores.get());
            self.bookparts.set(Value::cons(part.value(), self.bookparts.get()));
            self.scores.set(Value::NIL);
        }
    }

    pub fn add_bookpart(&self, part: Value) {
        self.add_scores_to_bookpart();
        if let Some(p) = part.downcast::<Book>() {
            p.set_parent(self);
        }
        self.bookparts.set(Value::cons(part, self.bookparts.get()));
    }

    /// Processes the book: interprets every score and collects the
    /// results in a paper book.  `None` if there were errors or there is
    /// no paper definition.
    pub fn process(&self, default_paper: &'static OutputDef, default_layout: &'static OutputDef) -> R<Option<&'static PaperBook>> {
        let _slice = crate::time_tracer::log_scope("Process book");
        self.process_part(Some(default_paper), default_layout, None)
    }

    fn process_bookparts(&self, output_paper_book: &'static PaperBook, paper: &'static OutputDef, layout: &'static OutputDef) -> R<()> {
        self.add_scores_to_bookpart();
        let mut parts = self.bookparts.get().list_to_vec().unwrap_or_default();
        parts.reverse();
        for part in parts {
            if let Some(book) = as_book(part) {
                let _slice = crate::time_tracer::log_scope("bookpart");
                if let Some(paper_book_part) = book.process_part(Some(paper), layout, Some(output_paper_book))? {
                    output_paper_book.add_bookpart(paper_book_part.value());
                }
            }
        }
        Ok(())
    }

    /// Processes one entry of `scores`.
    fn process_score(&self, score_scm: Value, output_paper_book: &'static PaperBook, layout: &'static OutputDef) -> R<()> {
        if let Some(score) = as_score(score_scm) {
            let _slice = crate::time_tracer::log_scope("score");
            let outputs = score.book_rendering(Some(output_paper_book.paper()), layout)?;
            for output in outputs.iter() {
                let Some(out) = crate::music_output::as_music_output(output) else { continue };
                match out.class_name() {
                    "Performance" => {
                        output_paper_book.add_performance(output);
                        // The \header blocks make the metadata accessible
                        // when the performance is written out.
                        if let Some(perf) = output.downcast::<crate::midi::performance::Performance>() {
                            for h in [output_paper_book.header_0.get(), output_paper_book.header.get(), score.header()] {
                                if ly_module::is_module(h) {
                                    perf.push_header(h);
                                }
                            }
                        }
                    }
                    "Paper_score" => {
                        if ly_module::is_module(score.header()) {
                            output_paper_book.add_score(score.header());
                        }
                        output_paper_book.add_score(output);
                    }
                    _ => {}
                }
            }
        } else if crate::parser::support::is_markup_list(score_scm)? || score_scm.downcast::<PageMarker>().is_some() {
            output_paper_book.add_score(score_scm);
        } else {
            return lilypot_scheme::error::misc("Book::process_score", "unexpected book element: ~S", &[score_scm]);
        }
        Ok(())
    }

    /// Concatenates all score or book part outputs into a paper book.
    fn process_part(
        &self,
        default_paper: Option<&'static OutputDef>,
        default_layout: &'static OutputDef,
        parent_part: Option<&'static PaperBook>,
    ) -> R<Option<&'static PaperBook>> {
        let paper = self.paper.get().or(default_paper);
        // The top book checks the scores for errors recursively.
        if parent_part.is_none() && self.error_found() {
            return Ok(None);
        }
        let Some(paper) = paper else { return Ok(None) };
        let paper_book = PaperBook::new(paper, parent_part)?;
        paper_book.header.set(self.header.get());
        if self.bookparts.get().is_pair() {
            self.process_bookparts(paper_book, paper, default_layout)?;
        } else {
            paper_book.paper().normalize();
            // Render in order of parsing.
            let mut scores = self.scores.get().list_to_vec().unwrap_or_default();
            scores.reverse();
            for s in scores {
                self.process_score(s, paper_book, default_layout)?;
            }
        }
        Ok(Some(paper_book))
    }

    pub fn error_found(&self) -> bool {
        self.scores.get().iter().filter_map(as_score).any(|s: &Score| s.error_found.get())
            || self.bookparts.get().iter().filter_map(|p| p.downcast::<Book>()).any(Book::error_found)
    }
}

impl Object for Book {
    fn type_name(&self) -> &'static str {
        "Book"
    }
}

pub fn as_book(v: Value) -> Option<&'static Book> {
    v.downcast::<Book>()
}

fn book_arg(subr: &str, v: Value) -> R<&'static Book> {
    assert_smob::<Book>(subr, 1, v, "Book")
}

/// `ly_append`: a fresh list of the elements of both.
fn append(a: Value, b: Value) -> Value {
    let items = a.list_to_vec().unwrap_or_default();
    Value::list_with_tail(&items, b)
}

pub(crate) fn init() {
    smob_predicate!("ly:book?", Book);
    smob_predicate!("ly:page-marker?", PageMarker);
    prim!("ly:make-book", 2, 0, true, |a| {
        let paper = assert_smob::<OutputDef>("ly_make_book", 1, a[0], "Output_def")?;
        let book = Book::new();
        book.paper.set(Some(paper));
        if ly_module::is_module(a[1]) {
            book.header.set(a[1]);
        }
        book.scores.set(append(Value::list(&a[2..]), book.scores.get()));
        Ok(book.value())
    });
    prim!("ly:book-process", 4, 0, false, |a| {
        let book = book_arg("ly_book_process", a[0])?;
        let paper = assert_smob::<OutputDef>("ly_book_process", 2, a[1], "Output_def")?;
        let layout = assert_smob::<OutputDef>("ly_book_process", 3, a[2], "Output_def")?;
        if let Some(pb) = book.process(paper, layout)? {
            pb.output(a[3])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:book-process-to-systems", 4, 0, false, |a| {
        let book = book_arg("ly_book_process_to_systems", a[0])?;
        let paper = assert_smob::<OutputDef>("ly_book_process_to_systems", 2, a[1], "Output_def")?;
        let layout = assert_smob::<OutputDef>("ly_book_process_to_systems", 3, a[2], "Output_def")?;
        if let Some(pb) = book.process(paper, layout)? {
            pb.classic_output(a[3])?;
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:make-book-part", 1, 0, false, |a| {
        let book = Book::new();
        book.scores.set(append(a[0], book.scores.get()));
        Ok(book.value())
    });
    prim!("ly:book-add-score!", 2, 0, false, |a| {
        book_arg("ly_book_add_score_x", a[0])?.add_score(a[1]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:book-add-bookpart!", 2, 0, false, |a| {
        book_arg("ly_book_add_bookpart_x", a[0])?.add_bookpart(a[1]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:book-book-parts", 1, 0, false, |a| Ok(book_arg("ly_book_book_parts", a[0])?.bookparts.get()));
    prim!("ly:book-paper", 1, 0, false, |a| { Ok(book_arg("ly_book_paper", a[0])?.paper.get().map_or(Value::FALSE, OutputDef::value)) });
    prim!("ly:book-header", 1, 0, false, |a| {
        let header = book_arg("ly_book_header", a[0])?.header.get();
        Ok(if ly_module::is_module(header) { header } else { Value::FALSE })
    });
    prim!("ly:book-set-header!", 2, 0, false, |a| {
        let book = book_arg("ly_book_set_header_x", a[0])?;
        if !ly_module::is_module(a[1]) {
            return type_error("ly_book_set_header_x", 2, a[1], "module");
        }
        book.header.set(a[1]);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:book-scores", 1, 0, false, |a| Ok(book_arg("ly_book_scores", a[0])?.scores.get()));

    prim!("ly:make-page-permission-marker", 2, 0, false, |a| {
        assert_type(a[0].is_symbol(), "ly_make_page_permission_marker", 1, a[0], "symbol")?;
        Ok(Value::foreign(PageMarker { symbol: a[0], permission: a[1], label: Value::NIL }))
    });
    prim!("ly:make-page-label-marker", 1, 0, false, |a| {
        assert_type(a[0].is_symbol(), "ly_make_page_label_marker", 1, a[0], "symbol")?;
        Ok(Value::foreign(PageMarker { symbol: Value::NIL, permission: Value::NIL, label: a[0] }))
    });
}
