//! Vertical layout of the systems and titles of one page
//! (lily/page-layout-problem.cc, lily/page-layout-problem-scheme.cc,
//! lily/include/page-layout-problem.hh).

use std::cell::Cell;

use lilytub_scheme::{R, Value, apply, error, number, prim, sym};

use crate::font::text_interface;
use crate::general::{assoc, assq};
use crate::grob::{extract_grob_set, has_interface};
use crate::layout::page_spacing::max;
use crate::layout::prelude::*;
use crate::misc::{contract, contract_sub_mul};
use crate::output_def::line_dimension_interval;
use crate::paper_book::PaperBook;
use crate::paper_score::as_paper_score;
use crate::prob::as_prob;
use crate::simple_spacer::SimpleSpacer;
use crate::spring::to_double;
use crate::stencil::as_stencil;

// A large stretch between a non-spaceable line and its non-affinity
// staff, and an even larger stretch between a non-spaceable line and the
// top or bottom of the page.  That way, a line with staff-affinity UP at
// the bottom of the page is still placed close to its staff.
const LARGE_STRETCH: f64 = 10e5;
const HUGE_STRETCH: f64 = 10e7;

/// Where upstream dereferences a null pointer.
fn null_dereference<T>(function: &str, what: &str) -> R<T> {
    error::misc(function, "~a: GNU LilyPond dereferences a null pointer for ~a", &[Value::str(function), Value::str(what)])
}

/// `ly_assoc_get (key, alist, default)`.
fn assoc_get(key: Value, alist: Value, default: Value) -> R {
    assert_type(alist.is_pair() || alist.is_nil(), "ly_assoc_get", 2, alist, "list")?;
    Ok(assoc(key, alist).and_then(|h| h.as_pair()).map_or(default, |p| p.cdr()))
}

/// `robust_list_ref`: element `i` of a list, or its last one.
fn robust_list_ref(mut i: i32, mut l: Value) -> R {
    while i > 0 && l.cdr()?.is_pair() {
        i -= 1;
        l = l.cdr()?;
    }
    l.car()
}

/// `printf ("%.1f")`.
fn one_decimal(x: f64) -> String {
    if x.is_nan() { (if x.is_sign_negative() { "-nan" } else { "nan" }).to_owned() } else { format!("{x:.1}") }
}

/// `Page_layout_problem::get_footnote_grobs`: the footnotes of the given
/// lines; the footnotes of titles and markups are represented by `None`.
pub fn get_footnote_grobs(lines: Value) -> R<Vec<Option<&'static Grob>>> {
    let mut footnotes = Vec::new();
    for line in lines.iter() {
        if let Some(g) = Grob::unsmob(line) {
            let Some(sys) = g.as_system() else {
                warn::programming_error("got a grob for footnotes that wasn't a System", "");
                continue;
            };
            let footnote_grobs = extract_grob_set(Some(sys.grob()), sym!("footnotes-after-line-breaking"))?;
            footnotes.extend(footnote_grobs.into_iter().map(Some));
        } else if let Some(p) = as_prob(line) {
            let stencils = p.get_property(sym!("footnotes"));
            for _ in stencils.iter() {
                footnotes.push(None);
            }
        }
    }

    Ok(footnotes)
}

/// `Page_layout_problem::get_footnote_count`: the number of footnotes
/// associated with the given lines.
pub fn get_footnote_count(lines: Value) -> R<usize> {
    Ok(get_footnote_grobs(lines)?.len())
}

/// `Page_layout_problem::get_footnotes_from_lines`: the list of the
/// footnote stencils of the lines.
pub fn get_footnotes_from_lines(lines: Value) -> R {
    let Some(first) = lines.as_pair() else { return Ok(Value::NIL) };

    let footnotes_added = if let Some(g) = Grob::unsmob(first.car()) {
        !g.get_property(sym!("footnote-stencil"))?.is_nil()
    } else if let Some(p) = as_prob(first.car()) {
        !p.get_property(sym!("footnote-stencil")).is_nil()
    } else {
        warn::programming_error("Systems on a page must be a prob or grob.", "");
        return Ok(Value::NIL);
    };
    if !footnotes_added {
        warn::programming_error("Footnotes must be added to lines before they are retrieved.", "");
        return Ok(Value::NIL);
    }

    let mut out = Vec::new();
    for line in lines.iter() {
        if let Some(g) = Grob::unsmob(line) {
            out.push(g.get_property(sym!("footnote-stencil"))?);
        } else if let Some(p) = as_prob(line) {
            out.push(p.get_property(sym!("footnote-stencil")));
        } else {
            warn::programming_error("Systems on a page must be a prob or grob.", "");
        }
    }

    Ok(Value::list(&out))
}

/// The stencil in the first element of a list, which upstream takes for
/// granted.
fn first_stencil(function: &str, list: Value) -> R<Stencil> {
    match as_stencil(list.car()?) {
        Some(st) => Ok(*st),
        None => null_dereference(function, "an object that is not a stencil"),
    }
}

/// `Page_layout_problem::add_footnotes_to_lines`: adds a footnote stencil
/// to each system.  This stencil may itself be comprised of several
/// footnotes.
///
/// This is a long function, but it seems better to keep it intact rather
/// than splitting it into parts.
pub fn add_footnotes_to_lines(lines: Value, mut counter: usize, pb: &PaperBook) -> R<()> {
    // First, we have to see how many footnotes are on this page.  We need
    // to do this first so that we can line them up.
    let paper = pb.paper();

    let mut number_footnote_table = pb.top_paper().c_variable("number-footnote-table").unwrap_or(Value::UNDEFINED);
    if !number_footnote_table.is_pair() {
        number_footnote_table = Value::NIL;
    }
    let numbering_function = paper.c_variable("footnote-numbering-function").unwrap_or(Value::UNDEFINED);
    let layout = paper.value();
    let props = apply(lily!("layout-extract-page-properties"), &[layout])?;
    let padding = to_real(paper.c_variable("footnote-padding").unwrap_or(Value::UNDEFINED), 0.0);
    let in_note_padding = to_real(paper.c_variable("in-note-padding").unwrap_or(Value::UNDEFINED), 0.0);
    let number_raise = to_real(paper.c_variable("footnote-number-raise").unwrap_or(Value::UNDEFINED), 0.0);

    let fn_grobs = get_footnote_grobs(lines)?;

    // Now, make the footnote stencils with the numbering function.
    // TODO upstream: this recalculates the numbering every time this
    // function is called, including once after the balloon prints are
    // called.
    let mut number_stencils: Vec<Stencil> = Vec::new();
    let mut in_text_number_markups: Vec<Value> = Vec::new();

    // Find the maximum X_AXIS length.
    let mut max_length = f64::NEG_INFINITY;

    for fn_grob in &fn_grobs {
        if let Some(g) = fn_grob {
            let assertion_function = g.get_property(sym!("numbering-assertion-function"))?;
            if assertion_function.is_procedure() {
                apply(assertion_function, &[Value::int(counter as i64)])?;
            }
        }
        let markup = apply(numbering_function, &[Value::int(counter as i64)])?;
        // Upstream checks that this is a stencil ("Your numbering function
        // needs to return a stencil."), which it always is.
        let st = text_interface::interpret_markup(paper, props, markup)?;
        in_text_number_markups.push(markup);
        number_stencils.push(st);

        if !st.extent(Axis::X).is_empty() {
            max_length = max(max_length, st.extent(Axis::X).at(RIGHT));
        }

        counter += 1;
    }

    let mut in_text_numbers = Value::list(&in_text_number_markups);

    // Translate each stencil such that it attains the correct maximum
    // length and bundle footnotes into a scheme object.
    for st in &mut number_stencils {
        if !st.extent(Axis::X).is_empty() {
            st.translate_axis(max_length - st.extent(Axis::X).at(RIGHT), Axis::X)?;
        }
    }
    let number_values: Vec<Value> = number_stencils.iter().map(|st| st.to_value()).collect();
    let mut numbers = Value::list(&number_values);

    // Build footnotes and in-notes.
    for line in lines.iter() {
        // Take care of musical systems.
        if let Some(g) = Grob::unsmob(line) {
            let Some(sys) = g.as_system() else {
                warn::programming_error("got a grob for footnotes that wasn't a System", "");
                continue;
            };
            let mut mol = Stencil::default();
            let mut in_note_mol = Stencil::default();
            let footnote_grobs = extract_grob_set(Some(sys.grob()), sym!("footnotes-after-line-breaking"))?;
            for footnote in footnote_grobs {
                let mut footnote_markup = footnote.get_property(sym!("footnote-text"))?;
                let orig = footnote.as_spanner();
                if let Some(orig) = orig
                    && orig.is_broken()
                {
                    footnote_markup = orig.broken_intos()[0].get_property(sym!("footnote-text"))?;
                }

                let props = apply(lily!("layout-extract-page-properties"), &[paper.value()])?;

                let mut footnote_stencil = text_interface::interpret_markup(paper, props, footnote_markup)?;
                let mut do_numbering = footnote.get_property_bool(sym!("automatically-numbered"))?;
                if let Some(orig) = orig
                    && orig.is_broken()
                {
                    for piece in orig.broken_intos() {
                        do_numbering = do_numbering || piece.get_property_bool(sym!("automatically-numbered"))?;
                    }
                }
                if do_numbering {
                    let annotation_scm = in_text_numbers.car()?;
                    footnote.set_property(sym!("text"), annotation_scm)?;
                    if let Some(orig) = orig {
                        orig.set_property(sym!("text"), annotation_scm)?;
                        if orig.is_broken() {
                            for piece in orig.broken_intos() {
                                piece.set_property(sym!("text"), annotation_scm)?;
                            }
                        }
                    }

                    let mut annotation = first_stencil("Page_layout_problem::add_footnotes_to_lines", numbers)?;
                    annotation.translate_axis(
                        footnote_stencil.extent(Axis::Y).at(UP) + number_raise - annotation.extent(Axis::Y).at(UP),
                        Axis::Y,
                    )?;
                    footnote_stencil.add_at_edge(Axis::X, LEFT, &annotation, 0.0)?;
                    numbers = numbers.cdr()?;
                    in_text_numbers = in_text_numbers.cdr()?;
                }
                if !footnote_stencil.is_empty() {
                    if footnote.get_property_bool(sym!("footnote"))? {
                        mol.add_at_edge(Axis::Y, DOWN, &footnote_stencil, padding)?;
                    } else {
                        in_note_mol.add_at_edge(Axis::Y, DOWN, &footnote_stencil, in_note_padding)?;
                    }
                }
            }
            sys.set_property(sym!("in-note-stencil"), in_note_mol.to_value())?;
            sys.set_property(sym!("footnote-stencil"), mol.to_value())?;
        }
        // Take care of top-level markups.
        else if let Some(p) = as_prob(line) {
            let stencils = p.get_property(sym!("footnotes"));
            let mut mol = Stencil::default();

            for st in stencils.iter() {
                // scm_caddar, scm_cadar
                let mut footnote_stencil = first_stencil("Page_layout_problem::add_footnotes_to_lines", st.cdr()?.cdr()?)?;
                let do_numbering = to_bool(st.cdr()?.car()?);
                let in_text_stencil;
                if do_numbering {
                    let mut annotation = first_stencil("Page_layout_problem::add_footnotes_to_lines", numbers)?;
                    let in_text_annotation = in_text_numbers.car()?;
                    in_text_stencil = text_interface::interpret_markup(paper, props, in_text_annotation)?.to_value();
                    annotation.translate_axis(
                        footnote_stencil.extent(Axis::Y).at(UP) + number_raise - annotation.extent(Axis::Y).at(UP),
                        Axis::Y,
                    )?;
                    footnote_stencil.add_at_edge(Axis::X, LEFT, &annotation, 0.0)?;
                    numbers = numbers.cdr()?;
                    in_text_numbers = in_text_numbers.cdr()?;
                } else {
                    in_text_stencil = Stencil::default().to_value();
                }
                number_footnote_table = Value::cons(Value::cons(st.car()?, in_text_stencil), number_footnote_table);
                if !footnote_stencil.is_empty() {
                    mol.add_at_edge(Axis::Y, DOWN, &footnote_stencil, padding)?;
                }
            }
            p.set_property(sym!("footnote-stencil"), mol.to_value());
        }
    }

    // Note that this line of code doesn't do anything if numbering isn't
    // turned on.
    pb.top_paper().set_variable(sym!("number-footnote-table"), number_footnote_table);
    Ok(())
}

/// `Page_layout_problem::get_footnote_separator_stencil`.
pub fn get_footnote_separator_stencil(paper: &'static OutputDef) -> R<Stencil> {
    let props = apply(lily!("layout-extract-page-properties"), &[paper.value()])?;

    let markup = paper.c_variable("footnote-separator-markup").unwrap_or(Value::UNDEFINED);

    if !text_interface::is_markup(markup)? {
        return Ok(Stencil::default());
    }

    text_interface::interpret_markup(paper, props, markup)
}

/// `Page_layout_problem::add_footnotes_to_footer`: the footer with the
/// footnote stencils (and the separator, if there are any) stacked on top.
pub fn add_footnotes_to_footer(footnotes: Value, mut foot: Stencil, pb: &PaperBook) -> R<Stencil> {
    let mut footnotes_found = false;
    let footnote_padding = to_real(pb.paper().c_variable("footnote-padding").unwrap_or(Value::UNDEFINED), 0.0);
    let footnote_footer_padding = to_real(pb.paper().c_variable("footnote-footer-padding").unwrap_or(Value::UNDEFINED), 0.0);

    let Some(mut footnotes) = footnotes.list_to_vec() else { return error::wrong_type("reverse", 1, footnotes) };
    footnotes.reverse();

    for s in footnotes {
        let Some(stencil) = as_stencil(s) else { continue };

        if !stencil.is_empty() {
            foot.add_at_edge(Axis::Y, UP, stencil, if !footnotes_found { footnote_footer_padding } else { footnote_padding })?;
            footnotes_found = true;
        }
    }

    if footnotes_found {
        let separator = get_footnote_separator_stencil(pb.paper())?;
        if !separator.is_empty() {
            foot.add_at_edge(Axis::Y, UP, &separator, footnote_padding)?;
        }
    }

    Ok(foot)
}

/// `Page_layout_problem::Element`: a system (its live staves) or a title
/// (a prob); either `staves` is empty or `prob` is `None`.
struct Element {
    prob: Option<&'static Prob>,
    staves: Vec<&'static Grob>,
    min_offsets: Vec<f64>,
    // The appropriate '*-*-spacing 'padding, and the skyline distance,
    // considering indentation, from the previous system.
    min_distance: f64,
    padding: f64,
}

/// `Page_layout_problem`: the rods and springs between the staves, systems
/// and titles of one page, and their solution.
pub struct PageLayoutProblem {
    springs: Vec<Spring>,
    elements: Vec<Element>,
    solution: Vec<f64>,
    force: f64,
    bottom_skyline: Skyline,
    bottom_loose_baseline: f64,
    page_height: f64,
    header_height: f64,
    footer_height: f64,
    header_padding: f64,
    footer_padding: f64,
    in_note_padding: f64,
    in_note_system_padding: f64,
    in_note_direction: Direction,
}

impl PageLayoutProblem {
    /// `Page_layout_problem (Paper_book *, SCM page, SCM systems)`: the
    /// book may be missing, and `page` need not be a page.
    pub fn new(pb: Option<&'static PaperBook>, page_scm: Value, systems: Value) -> R<PageLayoutProblem> {
        let page = as_prob(page_scm);
        let mut me = PageLayoutProblem {
            springs: Vec::new(),
            elements: Vec::new(),
            solution: Vec::new(),
            force: 0.0,
            bottom_skyline: Skyline::new(DOWN),
            bottom_loose_baseline: 0.0,
            page_height: 100.0,
            header_height: 0.0,
            footer_height: 0.0,
            header_padding: 0.0,
            footer_padding: 0.0,
            // Upstream never initializes in_note_padding_, and the other
            // two only if there is a book.
            in_note_padding: 0.0,
            in_note_system_padding: 0.0,
            in_note_direction: CENTER,
        };

        if let Some(page) = page {
            let head = as_stencil(page.get_property(sym!("head-stencil")));
            let foot = as_stencil(page.get_property(sym!("foot-stencil")));

            let mut foot_stencil = foot.copied().unwrap_or_default();

            if let Some(pb) = pb {
                let footnotes = get_footnotes_from_lines(systems)?;
                foot_stencil = add_footnotes_to_footer(footnotes, foot_stencil, pb)?;
            } else {
                warn::warning("A page layout problem has been initiated that cannot accommodate footnotes.", "");
            }

            me.header_height = head.map_or(0.0, |h| h.extent(Axis::Y).length());
            me.footer_height = foot_stencil.extent(Axis::Y).length();
            me.page_height = to_real(page.get_property(sym!("paper-height")), 100.0);
        }

        // Initially, bottom_skyline represents the top of the page.  Make
        // it solid, so that the top of the first system will be forced
        // below the top of the printable area.
        me.bottom_skyline.set_minimum_height(-me.header_height);

        let mut system_system_spacing = Value::NIL;
        let mut score_system_spacing = Value::NIL;
        let mut markup_system_spacing = Value::NIL;
        let mut score_markup_spacing = Value::NIL;
        let mut markup_markup_spacing = Value::NIL;

        // top_system_spacing controls the spring from the top of the
        // printable area to the first staff.  It allows the user to control
        // the offset of the first staff (as opposed to the top of the first
        // system) from the top of the page.  Similarly for
        // last_bottom_spacing.
        let mut top_system_spacing = Value::NIL;
        let mut last_bottom_spacing = Value::NIL;
        if let Some(pb) = pb {
            let paper = pb.paper();
            let var = |name: &str| paper.c_variable(name).unwrap_or(Value::UNDEFINED);
            system_system_spacing = var("system-system-spacing");
            score_system_spacing = var("score-system-spacing");
            markup_system_spacing = var("markup-system-spacing");
            score_markup_spacing = var("score-markup-spacing");
            markup_markup_spacing = var("markup-markup-spacing");
            last_bottom_spacing = var("last-bottom-spacing");
            top_system_spacing = var("top-system-spacing");
            if systems.as_pair().is_some_and(|p| as_prob(p.car()).is_some()) {
                top_system_spacing = var("top-markup-spacing");
            }

            // Note: the page height here does _not_ reserve space for
            // headers and footers.  This is because we want to anchor the
            // top-system-spacing spring at the _top_ of the header.
            me.page_height -= to_real(var("top-margin"), 0.0) + to_real(var("bottom-margin"), 0.0);

            read_spacing_spec(top_system_spacing, &mut me.header_padding, sym!("padding"));
            read_spacing_spec(last_bottom_spacing, &mut me.footer_padding, sym!("padding"));
            me.in_note_system_padding = to_real(var("in-note-system-padding"), 0.5);
            let direction = var("in-note-direction");
            me.in_note_direction = if Direction::is_scm(direction) { Direction::from_value(direction) } else { UP };
        }
        let mut last_system_was_title = false;

        let mut s = systems;
        while let Some(pair) = s.as_pair() {
            let first = s == systems;

            if let Some(g) = Grob::unsmob(pair.car()) {
                let Some(sys) = g.as_system() else {
                    warn::programming_error("got a grob for vertical spacing that wasn't a System", "");
                    s = pair.cdr();
                    continue;
                };

                let mut spec = system_system_spacing;
                if first {
                    spec = top_system_spacing;
                } else if last_system_was_title {
                    spec = markup_system_spacing;
                } else {
                    let Some(left_bound) = sys.get_bound(LEFT)? else {
                        return null_dereference("Page_layout_problem", "a system without a left bound");
                    };
                    if left_bound.get_rank() == 0 {
                        spec = score_system_spacing;
                    }
                }

                let mut spring = Spring::new(0.0, 0.0);
                let mut padding = 0.0;
                let Some(pscore) = as_paper_score(sys.paper_score()) else {
                    return null_dereference("Page_layout_problem", "a system without a paper score");
                };
                let indent = line_dimension_interval(pscore.layout(), sys.get_rank())?.at(LEFT);
                alter_spring_from_spacing_spec(spec, &mut spring);
                read_spacing_spec(spec, &mut padding, sym!("padding"));

                me.append_system(sys, &spring, indent, padding)?;
                last_system_was_title = false;
            } else if let Some(p) = as_prob(pair.car()) {
                let spec = if first {
                    top_system_spacing
                } else if last_system_was_title {
                    markup_markup_spacing
                } else {
                    score_markup_spacing
                };
                let mut spring = Spring::new(0.0, 0.0);
                let mut padding = 0.0;
                alter_spring_from_spacing_spec(spec, &mut spring);
                read_spacing_spec(spec, &mut padding, sym!("padding"));

                me.append_prob(p, &spring, padding)?;
                last_system_was_title = true;
            } else {
                warn::programming_error("got a system that was neither a Grob nor a Prob", "");
            }
            s = pair.cdr();
        }

        let mut last_spring = Spring::new(0.0, 0.0);
        let mut last_padding = 0.0;
        alter_spring_from_spacing_spec(last_bottom_spacing, &mut last_spring);
        read_spacing_spec(last_bottom_spacing, &mut last_padding, sym!("padding"));
        last_spring.ensure_min_distance(last_padding - me.bottom_skyline.max_height() + me.footer_height);
        me.springs.push(last_spring);

        if let Some(last) = me.elements.last() {
            let mut bottom_padding = 0.0;

            if let Some(p) = last.prob {
                bottom_padding = to_real(p.get_property(sym!("bottom-padding")), 0.0);
            } else if !last.staves.is_empty() {
                let details = get_element_details(last)?;
                bottom_padding = to_real(assoc_get(sym!("bottom-padding"), details, Value::FALSE)?, 0.0);
            }
            me.page_height -= bottom_padding;
        }
        Ok(me)
    }

    pub fn set_header_height(&mut self, height: f64) {
        self.header_height = height;
    }

    pub fn set_footer_height(&mut self, height: f64) {
        self.footer_height = height;
    }

    fn append_system(&mut self, sys: System, spring: &Spring, indent: f64, padding: f64) -> R<()> {
        let Some(align) = Grob::unsmob(sys.get_object(sym!("vertical-alignment"))?) else { return Ok(()) };

        align.set_property(sym!("positioning-done"), Value::TRUE)?;

        let all_elts = extract_grob_set(Some(align), sym!("elements"))?;
        let elts = filter_dead_elements(&all_elts)?;
        let minimum_offsets = crate::layout::align_interface::get_minimum_translations_without_min_dist(align, &elts, Axis::Y)?;
        let minimum_offsets_with_min_dist = crate::layout::align_interface::get_minimum_translations(align, &elts, Axis::Y)?;

        let mut up_skyline = Skyline::new(UP);
        let mut down_skyline = Skyline::new(DOWN);
        build_system_skyline(&elts, &minimum_offsets_with_min_dist, &mut up_skyline, &mut down_skyline)?;
        up_skyline.shift(indent);
        down_skyline.shift(indent);
        let in_note_stencil = as_stencil(sys.get_property(sym!("in-note-stencil"))?);

        if let Some(in_note_stencil) = in_note_stencil
            && in_note_stencil.extent(Axis::Y).length() > 0.0
        {
            sys.set_property(sym!("in-note-padding"), Value::real(self.in_note_padding))?;
            sys.set_property(sym!("in-note-system-padding"), Value::real(self.in_note_system_padding))?;
            sys.set_property(sym!("in-note-direction"), self.in_note_direction.to_value())?;
            let sky = if self.in_note_direction == UP { &mut up_skyline } else { &mut down_skyline };
            sky.set_minimum_height(contract(
                self.in_note_direction.sign(),
                self.in_note_system_padding + in_note_stencil.extent(Axis::Y).length(),
                sky.max_height(),
            ));
        }

        // We need to call distance with skyline-horizontal-padding because
        // the system skyline-horizontal-padding is not added during the
        // creation of an individual staff.  So we add the padding for the
        // distance check at the time of adding in the system.
        let mut minimum_distance =
            up_skyline.distance(&self.bottom_skyline, sys.get_property_real(sym!("skyline-horizontal-padding"), 0.0)?) + padding;

        let mut spring_copy = *spring;
        spring_copy.ensure_min_distance(minimum_distance);
        self.springs.push(spring_copy);

        if !elts.is_empty() && !is_spaceable(elts[0])? {
            // Store the minimum distance, considering relative indents,
            // for a loose line.
            let mut first_skyline = Skyline::new(UP);
            let sky_scm = elts[0].get_property(sym!("vertical-skylines"))?;
            let sky = SkylinePair::from_value(sky_scm)?;
            first_skyline.merge(&sky[UP]);
            first_skyline.shift(indent);
            minimum_distance = first_skyline.distance(&self.bottom_skyline, 0.0) - self.bottom_loose_baseline;
        }
        self.bottom_skyline = down_skyline;
        self.elements.push(Element {
            prob: None,
            staves: elts.clone(),
            min_offsets: minimum_offsets,
            min_distance: minimum_distance,
            padding,
        });

        // Add the springs for the VerticalAxisGroups in this system.

        // If the user has specified the offsets of the individual staves,
        // fix the springs at the given distances.  Otherwise, use
        // stretchable springs.
        let details = get_element_details(self.elements.last().expect("the element just added"))?;
        let mut manual_dists = assoc_get(sym!("alignment-distances"), details, Value::NIL)?;
        let mut last_spaceable_staff = 0;
        let mut found_spaceable_staff = false;
        for i in 0..elts.len() {
            if is_spaceable(elts[i])? {
                if !found_spaceable_staff {
                    // Ensure space for any loose lines above this system.
                    if i > 0 {
                        self.springs
                            .last_mut()
                            .expect("the spring just added")
                            .ensure_min_distance(self.bottom_loose_baseline - minimum_offsets_with_min_dist[i] + padding);
                    }
                    found_spaceable_staff = true;
                    last_spaceable_staff = i;
                    // We don't add a spring for the first staff, since we
                    // are only adding springs _between_ staves here.
                    continue;
                }

                let mut spring = Spring::new(0.5, 0.0);
                let mut spec = elts[last_spaceable_staff].get_property(sym!("staff-staff-spacing"))?;
                // In the event an override specifies
                // staff-staff-spacing.some-property, spec will be a
                // non-list pair with an unpure-pure container as cdr.
                // Remove it before continuing.
                if !spec.is_list() {
                    // spec needs to be an alist
                    spec = Value::cons(spec.car()?, Value::NIL);
                }

                // Substitute default values for any that are missing.
                let default_spacing = elts[last_spaceable_staff].get_property(sym!("default-staff-staff-spacing"))?;
                if default_spacing.is_pair() && spec.is_list() {
                    for entry in default_spacing.iter() {
                        if assq(entry.car()?, spec).is_none() {
                            spec = Value::cons(entry, spec);
                        }
                    }
                }

                alter_spring_from_spacing_spec(spec, &mut spring);

                // found_spaceable_staff is always true here.
                let min_distance = (if found_spaceable_staff { minimum_offsets_with_min_dist[last_spaceable_staff] } else { 0.0 })
                    - minimum_offsets_with_min_dist[i];
                spring.ensure_min_distance(min_distance);

                if let Some(dists) = manual_dists.as_pair() {
                    if number::is_number(dists.car()) {
                        let dy = to_double(dists.car())?;

                        spring.set_ideal_distance(dy);
                        spring.set_min_distance(dy);
                        spring.set_inverse_stretch_strength(0.0);
                    }
                    manual_dists = dists.cdr();
                }
                self.springs.push(spring);
                last_spaceable_staff = i;
            }
        }

        self.bottom_loose_baseline = if found_spaceable_staff {
            minimum_offsets_with_min_dist[last_spaceable_staff]
                - *minimum_offsets_with_min_dist.last().expect("a spaceable staff has an offset")
        } else {
            0.0
        };

        // Corner case: there was only one staff, and it wasn't spaceable.
        if !found_spaceable_staff && !elts.is_empty() {
            mark_as_spaceable(elts[0])?;
        }
        Ok(())
    }

    fn append_prob(&mut self, prob: &'static Prob, spring: &Spring, padding: f64) -> R<()> {
        let sky_scm = prob.get_property(sym!("vertical-skylines"));
        let mut minimum_distance = 0.0;
        let tight_spacing = to_bool(prob.get_property(sym!("tight-spacing")));

        if SkylinePair::is_scm(sky_scm) {
            let sky = SkylinePair::from_value(sky_scm)?;
            minimum_distance = max(sky[UP].distance(&self.bottom_skyline, 0.0), self.bottom_loose_baseline);
            self.bottom_skyline = sky[DOWN].clone();
        } else if let Some(sten) = as_stencil(prob.get_property(sym!("stencil"))) {
            let iv = sten.extent(Axis::Y);
            minimum_distance = iv.at(UP) - self.bottom_skyline.max_height();

            self.bottom_skyline.clear();
            self.bottom_skyline.set_minimum_height(iv.at(DOWN));
        }
        self.bottom_loose_baseline = 0.0;

        let mut spring_copy = *spring;
        if tight_spacing {
            spring_copy.set_min_distance(minimum_distance);
            spring_copy.set_inverse_stretch_strength(0.0);
            spring_copy.set_ideal_distance(0.0);
        } else {
            spring_copy.ensure_min_distance(minimum_distance + padding);
        }

        self.springs.push(spring_copy);
        self.elements.push(Element { prob: Some(prob), staves: Vec::new(), min_offsets: Vec::new(), min_distance: 0.0, padding });
        Ok(())
    }

    /// For ragged-last pages, we usually want to stretch the page so that
    /// it is not much more compressed than the previous page.  Here, if
    /// `ragged` is true and `fixed_force` is finite, the page is spaced
    /// using the given force; if that does not fit, the page is just
    /// filled (non-raggedly).
    fn solve_rod_spring_problem(&mut self, ragged: bool, fixed_force: f64) {
        let mut spacer = SimpleSpacer::new();

        for spring in &self.springs {
            spacer.add_spring(*spring);
        }

        let mut sol;
        if ragged && !fixed_force.is_infinite() {
            // We need to tell the spacer it isn't ragged.  Otherwise, it
            // will refuse to stretch.
            sol = spacer.solve(self.page_height, false);

            if spacer.configuration_length(fixed_force) <= self.page_height {
                sol.force = fixed_force;
            }

            // The force of the problem is left as it was.
            self.solution = spacer.spring_positions(sol.force, false);
        } else {
            sol = spacer.solve(self.page_height, ragged);
            self.force = sol.force;
            self.solution = spacer.spring_positions(sol.force, ragged);
        }

        if !sol.fits {
            let overflow = spacer.configuration_length(sol.force) - self.page_height;
            if ragged && overflow < 1e-6 {
                warn::warning("ragged-bottom was specified, but page must be compressed", "");
            } else {
                warn::warning(&format!("compressing over-full page by {} staff-spaces", one_decimal(overflow)), "");
                self.force = f64::NEG_INFINITY;
                let space_count = self.solution.len();
                let spacing_increment = overflow / (space_count.wrapping_sub(2) as f64);
                for (i, position) in self.solution.iter_mut().enumerate().skip(2) {
                    *position = contract_sub_mul(*position, (i - 1) as f64, spacing_increment);
                }
            }
        }
    }

    pub fn force(&self) -> f64 {
        self.force
    }

    /// The solution vector stores the position of every live
    /// VerticalAxisGroup and every title.  From that information,
    /// 1) within each system, stretch the staves so they land at the right
    ///    position;
    /// 2) find the offset of each system (relative to the printable area
    ///    of the page).
    fn find_system_offsets(&mut self) -> R {
        let mut system_offsets: Vec<Value> = Vec::new();

        // spring_idx 0 is the top of the page.  Interesting values start
        // from 1.
        let mut spring_idx = 1;
        let mut loose_lines: Vec<Option<&'static Grob>> = Vec::new();
        let mut loose_line_min_distances: Vec<f64> = Vec::new();
        let mut last_spaceable_line: Option<&'static Grob> = None;
        let mut last_spaceable_line_translation = 0.0;
        let mut last_title_extent = Interval::EMPTY;
        for element in &self.elements {
            if let Some(prob) = element.prob {
                system_offsets.push(Value::real(self.solution[spring_idx]));
                let Some(stencil) = as_stencil(prob.get_property(sym!("stencil"))) else {
                    return null_dereference("Page_layout_problem::find_system_offsets", "a title without a stencil");
                };
                let prob_extent = stencil.extent(Axis::Y);

                // Lay out any non-spaceable lines between this line and
                // the last one.
                if let Some(last) = loose_lines.last() {
                    let last = last.expect("the last loose line is a staff");
                    let loose_extent = last.extent(Some(last), Axis::Y)?;
                    let min_distance = -loose_extent.at(DOWN) + prob_extent.at(UP) + element.padding;

                    loose_line_min_distances.push(min_distance);
                    loose_lines.push(None);

                    distribute_loose_lines(
                        &loose_lines,
                        &loose_line_min_distances,
                        last_spaceable_line_translation,
                        -self.solution[spring_idx],
                    )?;
                    loose_lines.clear();
                    loose_line_min_distances.clear();
                }

                last_spaceable_line = None;
                last_spaceable_line_translation = -self.solution[spring_idx];
                last_title_extent = prob_extent;
                spring_idx += 1;
            } else {
                // Getting the signs right here is a little tricky.  The
                // configuration we return has zero at the top of the page
                // and positive numbers further down, as does the solution
                // vector.  Within a staff, however, positive numbers are
                // up.

                // These two positions are relative to the page (with
                // positive numbers being down).
                let first_staff_position = self.solution[spring_idx];
                let first_staff_min_translation = element.min_offsets.first().copied().unwrap_or(0.0);
                let system_position = first_staff_position + first_staff_min_translation;

                // Position the staves within this system.
                let min_offsets = &element.min_offsets;
                let mut found_spaceable_staff = false;
                for (staff_idx, &staff) in element.staves.iter().enumerate() {
                    staff.set_property(sym!("system-Y-offset"), Value::real(-system_position))?;

                    if is_spaceable(staff)? {
                        // This is relative to the system: negative numbers
                        // are down.
                        staff.translate_axis(system_position - self.solution[spring_idx], Axis::Y);

                        // Lay out any non-spaceable lines between this
                        // line and the last one.
                        if !loose_lines.is_empty() {
                            if staff_idx != 0 {
                                loose_line_min_distances.push(min_offsets[staff_idx - 1] - min_offsets[staff_idx]);
                            } else {
                                // A null line to break any staff-affinity
                                // from the previous system.
                                loose_line_min_distances.push(0.0);
                                loose_lines.push(None);
                                loose_line_min_distances.push(element.padding - min_offsets[0]);
                            }
                            loose_lines.push(Some(staff));

                            distribute_loose_lines(
                                &loose_lines,
                                &loose_line_min_distances,
                                last_spaceable_line_translation,
                                -self.solution[spring_idx],
                            )?;
                            loose_lines.clear();
                            loose_line_min_distances.clear();
                        }
                        last_spaceable_line = Some(staff);
                        last_spaceable_line_translation = -self.solution[spring_idx];
                        found_spaceable_staff = true;
                        spring_idx += 1;
                    } else {
                        if staff.extent(Some(staff), Axis::Y)?.is_empty() {
                            continue;
                        }

                        if loose_lines.is_empty() {
                            loose_lines.push(last_spaceable_line);
                        }

                        if staff_idx != 0 {
                            // NOTE: the way we do distances between loose
                            // lines (and other lines too, actually) is not
                            // the most accurate way possible: we only
                            // insert rods between adjacent lines.
                            loose_line_min_distances.push(min_offsets[staff_idx - 1] - min_offsets[staff_idx]);
                        } else {
                            // This is the first line in a system.
                            let min_dist;
                            if loose_lines.last().is_some_and(Option::is_some) {
                                // Distance to the final line in the
                                // preceding system, including
                                // 'system-system-spacing 'padding.
                                min_dist = element.min_distance + element.padding;
                                // A null line to break any staff-affinity
                                // for the previous system.
                                loose_line_min_distances.push(0.0);
                                loose_lines.push(None);
                            } else if !last_title_extent.is_empty() {
                                // Distance to the preceding title,
                                // including 'markup-system-spacing
                                // 'padding.
                                min_dist = staff.extent(Some(staff), Axis::Y)?.at(UP) - last_title_extent.at(DOWN) + element.padding;
                            } else {
                                // Distance to the top margin.
                                min_dist = self.header_padding + self.header_height + staff.extent(Some(staff), Axis::Y)?.at(UP);
                            }

                            loose_line_min_distances.push(min_dist);
                        }
                        loose_lines.push(Some(staff));
                    }
                }

                // Corner case: even if a system has no live staves, it
                // still takes up one spring (a system with one live staff
                // also takes up one spring), which we need to increment
                // past.
                if !found_spaceable_staff {
                    spring_idx += 1;
                }

                system_offsets.push(Value::real(system_position));
            }
        }

        if let Some(last) = loose_lines.last() {
            let Some(last) = *last else {
                return null_dereference("Page_layout_problem::find_system_offsets", "a null loose line");
            };
            let last_ext = last.extent(Some(last), Axis::Y)?;
            loose_line_min_distances.push(-last_ext.at(DOWN) + self.footer_height + self.footer_padding);
            loose_lines.push(None);

            distribute_loose_lines(&loose_lines, &loose_line_min_distances, last_spaceable_line_translation, -self.page_height)?;
        }

        assert!(spring_idx == self.solution.len() - 1, "Page_layout_problem::find_system_offsets: springs and elements disagree");
        Ok(Value::list(&system_offsets))
    }

    /// The offsets of the systems on a page that is spaced with the given
    /// force if that fits.
    pub fn fixed_force_solution(&mut self, force: f64) -> R {
        self.solve_rod_spring_problem(true, force);
        self.find_system_offsets()
    }

    /// The offsets of the systems from the top of the printable area.
    pub fn solution(&mut self, ragged: bool) -> R {
        self.solve_rod_spring_problem(ragged, f64::NEG_INFINITY);
        self.find_system_offsets()
    }
}

/// `Page_layout_problem::distribute_loose_lines`: given two lines that are
/// already spaced (the first and last elements of `loose_lines`),
/// distributes some unspaced lines between them.  `first_translation` and
/// `last_translation` are relative to the page.
fn distribute_loose_lines(
    loose_lines: &[Option<&'static Grob>],
    min_distances: &[f64],
    first_translation: f64,
    last_translation: f64,
) -> R<()> {
    let mut spacer = SimpleSpacer::new();
    for i in 0..loose_lines.len().saturating_sub(1) {
        let spec = get_spacing_spec(loose_lines[i], loose_lines[i + 1], false, 0, i32::MAX as usize)?;
        let mut spring = Spring::new(1.0, 0.0);
        alter_spring_from_spacing_spec(spec, &mut spring);
        spring.ensure_min_distance(min_distances[i]);
        spacer.add_spring(spring);
    }

    // Remember: offsets are decreasing, since we're going from UP to DOWN!
    let sol = spacer.solve(first_translation - last_translation, false);

    let solution = spacer.spring_positions(sol.force, false);
    for i in 1..solution.len().saturating_sub(1) {
        if let Some(line) = loose_lines[i] {
            let system_offset = to_double(line.get_property(sym!("system-Y-offset"))?)?;
            line.translate_axis(first_translation - solution[i] - system_offset, Axis::Y);
        }
    }
    Ok(())
}

/// `Page_layout_problem::build_system_skyline`: builds upper and lower
/// skylines for a system.  We don't yet know the positions of the staves
/// within the system, so we make the skyline as conservative as possible.
/// That is, for the upper skyline, we pretend that all of the staves in
/// the system are packed together close to the top system; for the lower
/// skyline, we pretend that all of the staves are packed together close to
/// the bottom system.
///
/// The upper skyline is relative to the top staff; the lower skyline is
/// relative to the bottom staff.
fn build_system_skyline(staves: &[&'static Grob], minimum_translations: &[f64], up: &mut Skyline, down: &mut Skyline) -> R<()> {
    if minimum_translations.is_empty() {
        return Ok(());
    }

    assert!(staves.len() == minimum_translations.len(), "Page_layout_problem::build_system_skyline: one translation per staff");
    let first_translation = minimum_translations[0];
    let mut last_spaceable_dy = 0.0;
    let mut first_spaceable_dy = 0.0;
    let mut found_spaceable_staff = false;

    for (i, &g) in staves.iter().enumerate() {
        let dy = minimum_translations[i] - first_translation;
        let sky_scm = g.get_property(sym!("vertical-skylines"))?;
        if SkylinePair::is_scm(sky_scm) {
            let sky = SkylinePair::from_value(sky_scm)?;
            up.raise(-dy);
            up.merge(&sky[UP]);
            up.raise(dy);

            down.raise(-dy);
            down.merge(&sky[DOWN]);
            down.raise(dy);
        }
        if is_spaceable(g)? {
            if !found_spaceable_staff {
                found_spaceable_staff = true;
                first_spaceable_dy = dy;
            }
            last_spaceable_dy = dy;
        }
    }

    // Leave the up skyline at a position relative to the top spaceable
    // staff.
    up.raise(-first_spaceable_dy);

    // Leave the down skyline at a position relative to the bottom
    // spaceable staff.
    down.raise(-last_spaceable_dy);
    Ok(())
}

/// `Page_layout_problem::get_details (Element const &)`.
fn get_element_details(elt: &Element) -> R {
    let Some(last) = elt.staves.last() else { return Ok(Value::NIL) };

    match last.get_system()? {
        Some(sys) => get_details(sys.spanner()),
        None => null_dereference("Page_layout_problem::get_details", "a staff that is on no system"),
    }
}

/// `Page_layout_problem::get_details (Spanner *)`: the
/// `line-break-system-details` of the column the spanner starts at.
pub fn get_details(sp: Spanner) -> R {
    match sp.get_bound(LEFT)? {
        Some(bound) => bound.get_property(sym!("line-break-system-details")),
        None => null_dereference("Page_layout_problem::get_details", "a spanner without a left bound"),
    }
}

/// `Page_layout_problem::is_spaceable`: whether a vertical axis group is
/// a staff, as opposed to a line (lyrics, dynamics, ...) that is placed
/// near a staff.
pub fn is_spaceable(g: &'static Grob) -> R<bool> {
    Ok(!number::is_number(g.get_property(sym!("staff-affinity"))?))
}

fn mark_as_spaceable(g: &'static Grob) -> R<()> {
    g.set_property(sym!("staff-affinity"), Value::FALSE)
}

/// `Page_layout_problem::read_spacing_spec`: if the alist `spec` has a
/// number for `sym`, stores it in `dest`.
pub fn read_spacing_spec(spec: Value, dest: &mut f64, sym: Value) -> bool {
    // scm_sloppy_assq: `spec` may be anything.
    if let Some(pair) = assq(sym, spec).and_then(|h| h.as_pair())
        && number::is_number(pair.cdr())
        && let Some(x) = number::to_f64(pair.cdr())
    {
        *dest = x;
        return true;
    }
    false
}

/// `Page_layout_problem::get_fixed_spacing`: the forced, fixed spacing
/// between `before` and `after` if there is one, otherwise negative
/// infinity.  If `after` is spaceable, it is the (`spaceable_index` + 1)th
/// spaceable grob in its alignment.
pub fn get_fixed_spacing(
    before: &'static Grob,
    after: &'static Grob,
    spaceable_index: i32,
    pure: bool,
    start: usize,
    end: usize,
) -> R<f64> {
    let after_sp = after.as_spanner();
    let cache_symbol =
        if is_spaceable(before)? && is_spaceable(after)? { sym!("spaceable-fixed-spacing") } else { sym!("loose-fixed-spacing") };
    if pure {
        let Some(after_sp) = after_sp else {
            return null_dereference("Page_layout_problem::get_fixed_spacing", "a grob that is not a spanner");
        };
        // The result of this function doesn't depend on "end," so we can
        // reduce the size of the cache by ignoring it.
        if let Some(cached) = after_sp.get_cached_pure_property(cache_symbol, start, 0)
            && number::is_number(cached)
        {
            return Ok(to_real(cached, 0.0));
        }
    }

    let mut ret = f64::NEG_INFINITY;

    // If we're pure, then paper-columns have not had their systems set,
    // and so elts[i]->get_system () is unreliable.
    let sys = if pure { Grob::get_system_of(before) } else { before.get_system()? };
    let left_bound = match sys {
        Some(sys) => sys.get_maybe_pure_bound(LEFT, pure, start, end)?,
        None => None,
    };

    if is_spaceable(before)?
        && is_spaceable(after)?
        && let Some(left_bound) = left_bound
    {
        let details = left_bound.get_property(sym!("line-break-system-details"))?;
        let manual_dists = assoc_get(sym!("alignment-distances"), details, Value::NIL)?;
        if manual_dists.is_pair() {
            let forced = robust_list_ref(spaceable_index - 1, manual_dists)?;
            if number::is_number(forced) {
                ret = max(ret, to_double(forced)?);
            }
        }
    }

    // Cache the result.  As above, we ignore "end."
    if pure && let Some(after_sp) = after_sp {
        after_sp.cache_pure_property(cache_symbol, start, 0, Value::real(ret));
    }

    Ok(ret)
}

fn add_stretchability(alist: Value, stretch: f64) -> Value {
    if assq(sym!("stretchability"), alist).is_none() {
        return Value::cons(Value::cons(sym!("stretchability"), Value::real(stretch)), alist);
    }

    alist
}

thread_local! {
    /// Whether "staff-affinities should only decrease" was reported.
    static WARNED_AFFINITIES: Cell<bool> = const { Cell::new(false) };
}

/// `Page_layout_problem::get_spacing_spec`: the spacing spec connecting
/// `before` to `after`.
pub fn get_spacing_spec(before: Option<&'static Grob>, after: Option<&'static Grob>, pure: bool, start: usize, end: usize) -> R {
    // If there are no spacing wishes, return a very flexible spring.  This
    // will occur, for example, if there are lyrics at the bottom of the
    // page, in which case we don't want the spring from the lyrics to the
    // bottom of the page to have much effect.
    let (Some(before), Some(after)) = (before, after) else { return Ok(add_stretchability(Value::NIL, HUGE_STRETCH)) };

    if is_spaceable(before)? {
        if is_spaceable(after)? {
            before.get_maybe_pure_property(sym!("staff-staff-spacing"), pure, start, end)
        } else {
            let affinity = Direction::from_value(after.get_maybe_pure_property(sym!("staff-affinity"), pure, start, end)?);
            if affinity == DOWN {
                Ok(add_stretchability(
                    after.get_maybe_pure_property(sym!("nonstaff-unrelatedstaff-spacing"), pure, start, end)?,
                    LARGE_STRETCH,
                ))
            } else {
                after.get_maybe_pure_property(sym!("nonstaff-relatedstaff-spacing"), pure, start, end)
            }
        }
    } else if is_spaceable(after)? {
        let affinity = Direction::from_value(before.get_maybe_pure_property(sym!("staff-affinity"), pure, start, end)?);
        if affinity == UP {
            Ok(add_stretchability(
                before.get_maybe_pure_property(sym!("nonstaff-unrelatedstaff-spacing"), pure, start, end)?,
                LARGE_STRETCH,
            ))
        } else {
            before.get_maybe_pure_property(sym!("nonstaff-relatedstaff-spacing"), pure, start, end)
        }
    } else {
        let before_affinity = Direction::from_value(before.get_maybe_pure_property(sym!("staff-affinity"), pure, start, end)?);
        let after_affinity = Direction::from_value(after.get_maybe_pure_property(sym!("staff-affinity"), pure, start, end)?);
        if after_affinity > before_affinity && !WARNED_AFFINITIES.with(Cell::get) && !pure {
            warn::warning("staff-affinities should only decrease", "");
            WARNED_AFFINITIES.with(|w| w.set(true));
        }
        // Both branches read the same property, as upstream.
        if before_affinity != UP || after_affinity != DOWN {
            return before.get_maybe_pure_property(sym!("nonstaff-nonstaff-spacing"), pure, start, end);
        }
        Ok(add_stretchability(before.get_maybe_pure_property(sym!("nonstaff-unrelatedstaff-spacing"), pure, start, end)?, LARGE_STRETCH))
    }
}

fn alter_spring_from_spacing_spec(spec: Value, spring: &mut Spring) {
    let mut space = 0.0;
    let mut stretch = 0.0;
    let mut min_dist = 0.0;
    if read_spacing_spec(spec, &mut space, sym!("basic-distance")) {
        spring.set_ideal_distance(space);
    }
    if read_spacing_spec(spec, &mut min_dist, sym!("minimum-distance")) {
        spring.set_min_distance(min_dist);
    }
    spring.set_default_strength();

    if read_spacing_spec(spec, &mut stretch, sym!("stretchability")) {
        spring.set_inverse_stretch_strength(stretch);
    }
}

/// The live elements of `input`; hara-kiri staves get the opportunity to
/// die first.
fn filter_dead_elements(input: &[&'static Grob]) -> R<Vec<&'static Grob>> {
    let mut output = Vec::new();
    for &g in input {
        if has_interface(Some(g), sym!("hara-kiri-group-spanner-interface")) {
            crate::layout::hara_kiri_group_spanner::consider_suicide(g)?;
        }

        if g.is_live() {
            output.push(g);
        }
    }

    Ok(output)
}

pub(crate) fn init() {
    prim!("ly:get-spacing-spec", 2, 0, false, |a| {
        let from = assert_smob::<Grob>("ly_get_spacing_spec", 1, a[0], "Grob")?;
        let to = assert_smob::<Grob>("ly_get_spacing_spec", 2, a[1], "Grob")?;

        get_spacing_spec(Some(from), Some(to), false, 0, 0)
    });
}
