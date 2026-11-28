//! lily/bar-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;

use lilytub_scheme::value::equal;
use lilytub_scheme::{R, Value, apply, number, sym};

use crate::context::{Context, find_context_above, scaled_measure_position};
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::geometry::{CENTER, Direction, LEFT, RIGHT, START};
use crate::grob::{Item, Spanner};
use crate::prob::{Prob, as_stream_event, assign_event_once};
use crate::rational::Rational;
use crate::scm::{is_integer, is_rational, to_bool, to_rational};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, lily, translator_listeners};

/// The layers a bar line can come from.
#[derive(Clone, Copy)]
enum BarType {
    UnderlyingRepeat,
    UnderlyingCaesura,
    Submeasure,
    Measure,
    Caesura,
    Section,
    Fine,
    Repeat,
}

/// From high to low priority.  This order could be user-configurable, but
/// most of the permutations are probably not useful enough.
const TYPES_BY_PRIORITY: [BarType; 8] = [
    BarType::Repeat,
    BarType::Fine,
    BarType::Section,
    BarType::Caesura,
    BarType::Measure,
    BarType::Submeasure,
    BarType::UnderlyingCaesura,
    BarType::UnderlyingRepeat,
];

#[derive(Clone, Copy, Default)]
struct Observations {
    repeat_end: bool,
    repeat_start: bool,
    segno: bool,
}

pub struct BarEngraver {
    caesura_ev: Cell<Option<&'static Prob>>,
    // The three `Boolean_event_listener`s.
    fine_heard: Cell<bool>,
    section_heard: Cell<bool>,
    underlying_repeat_heard: Cell<bool>,

    observations: Cell<Observations>,
    glyph: Cell<Value>,
    glyph_left: Cell<Value>,
    glyph_right: Cell<Value>,
    /// The value of submeasureStructure the positions were computed from;
    /// #f forces the initial calculation.
    submeasure_structure: Cell<Value>,
    submeasure_positions: RefCell<Vec<Rational>>,
    /// The length of the submeasure structure in whole notes.  It normally
    /// equals the measure length, but in music with irregular measures the
    /// structure may be longer than the current measure (and be used only
    /// partly) or shorter (and be repeated to fill the measure).
    submeasure_period: Cell<Rational>,
    bar: Cell<Option<Item>>,
    spanners: RefCell<Vec<Spanner>>,
    first_time: Cell<bool>,
    has_any_glyph: Cell<bool>,
}

impl BarEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(BarEngraver {
            caesura_ev: Cell::new(None),
            fine_heard: Cell::new(false),
            section_heard: Cell::new(false),
            underlying_repeat_heard: Cell::new(false),
            observations: Cell::new(Observations::default()),
            glyph: Cell::new(Value::NIL),
            glyph_left: Cell::new(Value::NIL),
            glyph_right: Cell::new(Value::NIL),
            submeasure_structure: Cell::new(Value::FALSE),
            submeasure_positions: RefCell::new(Vec::new()),
            submeasure_period: Cell::new(Rational::ZERO),
            bar: Cell::new(None),
            spanners: RefCell::new(Vec::new()),
            first_time: Cell::new(true),
            has_any_glyph: Cell::new(false),
        }))
    }

    // DEFER upstream: consider refactoring this.  Other engravers will
    // probably want to do some of this too.
    fn is_at_submeasure_division(&self, tr: &'static Translator) -> bool {
        // Recompute submeasure positions after changes in submeasureStructure.
        let structure_scm = tr.get_property(sym!("submeasureStructure"));
        if self.submeasure_structure.get() != structure_scm {
            // eq? considers object identity; therefore, someone must have
            // set the property since the last time we checked, though its
            // value is not necessarily different.
            self.submeasure_structure.set(structure_scm);

            let mut positions = self.submeasure_positions.borrow_mut();
            positions.clear();
            positions.push(Rational::ZERO);
            let mut sum: Option<Rational> = None;
            for elt in structure_scm.iter() {
                let elt = to_rational(elt);
                let next = match sum {
                    Some(s) => s + elt,
                    None => elt,
                };
                sum = Some(next);
                positions.push(next);
            }
            // The last element of the result is the period of the structure
            // in units of beatBase.  If the submeasureStructure is empty,
            // the period is zero, and that is a special case below.
            let mut period = positions.pop().expect("at least the zero position");
            // Convert units from beats to whole notes.
            let bb = tr.get_property(sym!("beatBase"));
            let beat_base = if is_rational(bb) { to_rational(bb) } else { Rational::new(1, 4) };
            period *= beat_base;
            self.submeasure_period.set(period);
            for pos in positions.iter_mut() {
                *pos *= beat_base;
            }
        }

        // A submeasure can only begin when the main part of the current
        // time advances.  Any later timestep with the same main part isn't
        // a candidate for a submeasure bar line.
        let global = tr.find_global_context();
        if global.now_mom().main_part == global.previous_moment().main_part {
            return false;
        }

        let period = self.submeasure_period.get();
        if period == Rational::ZERO {
            // No submeasure structure is defined.  If we're at a measure
            // boundary, say that we're also at a submeasure boundary.
            return to_bool(tr.get_property(sym!("measureStartNow")));
        }

        let pos = scaled_measure_position(tr.context(), period);
        self.submeasure_positions.borrow().contains(&pos.main_part)
    }

    /// Reads caesuraType and passes it through caesuraTypeTransform.
    // TODO upstream: Caesura_engraver and Divisio_engraver also do this.
    fn get_caesura_type(ctx: &'static Context, ev: &'static Prob) -> R {
        let mut caesura_type = ctx.get_property(sym!("caesuraType"));

        // A symbol list describing the user-provided articulations.
        let mut user_artic_types = Vec::new();
        for art in ev.get_property(sym!("articulations")).iter() {
            // Upstream dereferences the list element without checking.
            let Some(art) = as_stream_event(art) else {
                return lilytub_scheme::error::misc("Bar_engraver", "articulation of a caesura event is not a stream event", &[]);
            };
            let a_type = art.get_property(sym!("articulation-type"));
            if a_type.is_symbol() {
                user_artic_types.push(a_type);
            }
        }

        // Add the user's articulations to the caesuraType value.
        caesura_type = Value::cons(Value::cons(sym!("articulations"), Value::list(&user_artic_types)), caesura_type);
        // Pass caesuraType through the transform function, if it is set.
        let transform = ctx.get_property(sym!("caesuraTypeTransform"));
        if transform.is_procedure() {
            caesura_type = apply(transform, &[ctx.value(), caesura_type, Value::NIL /* observations */])?;
        }
        Ok(caesura_type)
    }

    /// Zero or more BarLine.glyph values from highest to lowest priority.
    fn calc_bar_type(&self, tr: &'static Translator) -> R<Vec<Value>> {
        let caesura_ev = self.caesura_ev.get();
        let caesura_type = match caesura_ev {
            Some(ev) => BarEngraver::get_caesura_type(tr.context(), ev)?,
            None => Value::NIL,
        };

        let observations = self.observations.get();
        let segno = observations.segno && tr.get_property(sym!("segnoStyle")) == sym!("bar-line");

        // A bar type that is a string, as a fresh string.
        let as_bar = |s: Value| if s.is_string() { s.as_string().map(Value::string) } else { None };
        // The named bar-type context property.
        let read_bar = |context_prop_sym: Value| as_bar(tr.get_property(context_prop_sym));
        // The requested bar subproperty ('bar-line or 'underlying-bar-line)
        // of the caesura properties.
        let read_caesura_bar = |subprop_sym: Value| {
            as_bar(crate::general::assq(subprop_sym, caesura_type).and_then(|e| e.as_pair()).map_or(Value::FALSE, |p| p.cdr()))
        };
        let fine = self.fine_heard.get();

        let mut glyphs = Vec::new();
        for layer in TYPES_BY_PRIORITY {
            let ub = match layer {
                // TODO upstream: move this jenga tower into a Scheme
                // callback if further customizability is desired.
                BarType::Repeat => {
                    if segno {
                        if observations.repeat_start {
                            if observations.repeat_end {
                                read_bar(sym!("doubleRepeatSegnoBarType"))
                            } else if fine {
                                read_bar(sym!("fineStartRepeatSegnoBarType"))
                            } else {
                                read_bar(sym!("startRepeatSegnoBarType"))
                            }
                        } else if observations.repeat_end {
                            read_bar(sym!("endRepeatSegnoBarType"))
                        } else if fine {
                            read_bar(sym!("fineSegnoBarType"))
                        } else {
                            read_bar(sym!("segnoBarType"))
                        }
                    } else if observations.repeat_start {
                        if observations.repeat_end { read_bar(sym!("doubleRepeatBarType")) } else { read_bar(sym!("startRepeatBarType")) }
                    } else if observations.repeat_end {
                        read_bar(sym!("endRepeatBarType"))
                    } else {
                        None
                    }
                }
                BarType::Fine => {
                    if fine {
                        read_bar(sym!("fineBarType"))
                    } else {
                        None
                    }
                }
                // Gould writes that "[a] thin double barline ... marks the
                // written end of the music when this is not the end of the
                // piece" (Behind Bars, p.240).  That is not a default: the
                // input is possibly not a finished work.
                BarType::Section => {
                    if self.section_heard.get() {
                        read_bar(sym!("sectionBarType"))
                    } else {
                        None
                    }
                }
                BarType::Caesura => {
                    if caesura_ev.is_some() {
                        read_caesura_bar(sym!("bar-line"))
                    } else {
                        None
                    }
                }
                BarType::Measure => {
                    if !self.first_time.get() && to_bool(tr.get_property(sym!("measureStartNow"))) {
                        read_bar(sym!("measureBarType"))
                    } else {
                        None
                    }
                }
                BarType::Submeasure => {
                    if !self.first_time.get()
                        && to_bool(tr.get_property(sym!("submeasureBarsEnabled")))
                        && self.is_at_submeasure_division(tr)
                    {
                        read_bar(sym!("submeasureBarType"))
                    } else {
                        None
                    }
                }
                BarType::UnderlyingCaesura => {
                    if caesura_ev.is_some() {
                        read_caesura_bar(sym!("underlying-bar-line"))
                    } else {
                        None
                    }
                }
                BarType::UnderlyingRepeat => {
                    if self.underlying_repeat_heard.get() {
                        read_bar(sym!("underlyingRepeatBarType"))
                    } else {
                        None
                    }
                }
            };
            if let Some(ub) = ub {
                glyphs.push(ub);
            }
        }
        Ok(glyphs)
    }

    fn listen_caesura(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        assign_event_once(&self.caesura_ev, ev);
        Ok(())
    }

    fn listen_segno_mark(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Ignore a default segno at the beginning of a piece, just like
        // Mark_tracking_translator.
        if self.first_time.get() {
            let label = ev.get_property(sym!("label"));
            if !is_integer(label) {
                // \segnoMark \default
                return Ok(());
            }
        }
        let mut observations = self.observations.get();
        observations.segno = true;
        self.observations.set(observations);
        Ok(())
    }

    fn listen_fine(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.fine_heard.set(true);
        Ok(())
    }

    fn listen_section(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.section_heard.set(true);
        Ok(())
    }

    // ad-hoc-jump, coda-mark and dal-segno events all go to the listener
    // for underlying repeat bars.
    fn listen_ad_hoc_jump(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.underlying_repeat_heard.set(true);
        Ok(())
    }

    fn listen_coda_mark(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.underlying_repeat_heard.set(true);
        Ok(())
    }

    fn listen_dal_segno(&self, _tr: &'static Translator, _ev: &'static Prob) -> R<()> {
        self.underlying_repeat_heard.set(true);
        Ok(())
    }

    fn acknowledge_end_spanner(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let sp = info.spanner_arg()?;
        // Without a bar line, avoid a little work.
        if self.bar.get().is_some() && sp.get_property_bool(sym!("to-barline"))? {
            self.spanners.borrow_mut().push(sp);
        }
        Ok(())
    }

    fn acknowledge_span_bar_stub(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let stub = info.item_arg()?;
        if self.bar.get().is_none() {
            // Tell Span_bar_engraver that drawing a bar to this context is
            // unwanted.
            stub.set_property(sym!("allow-span-bar"), Value::FALSE)?;
            stub.set_property(sym!("allow-span-bar-above"), Value::FALSE)?;
        }
        Ok(())
    }
}

/// `from_scm (scm_car (options), dflt)` for a count.
fn count_option(options: Value, dflt: i64) -> i64 {
    match options.as_pair() {
        Some(p) if number::is_exact_integer(p.car()) => number::to_i64(p.car()).unwrap_or(dflt),
        _ => dflt,
    }
}

fn listeners() -> Value {
    translator_listeners!(BarEngraver, "Bar_engraver";
        "caesura" => listen_caesura,
        "segno_mark" => listen_segno_mark,
        "fine" => listen_fine,
        "section" => listen_section,
        "ad_hoc_jump" => listen_ad_hoc_jump,
        "coda_mark" => listen_coda_mark,
        "dal_segno" => listen_dal_segno,
    )
}

impl TranslatorImpl for BarEngraver {
    fn class_name(&self) -> &'static str {
        "Bar_engraver"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver(&self) -> bool {
        true
    }
    fn is_midi(&self) -> bool {
        false
    }
    fn listener_list(&self) -> Value {
        listeners()
    }
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        let table = if start_end == START {
            engraver_acknowledgers!(BarEngraver, "Bar_engraver";
                "span_bar_stub" => acknowledge_span_bar_stub,
            )
        } else {
            engraver_acknowledgers!(BarEngraver, "Bar_engraver";
                "spanner" => acknowledge_end_spanner,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn initialize(&self, tr: &'static Translator) -> R<()> {
        tr.context().set_property(sym!("currentBarLine"), Value::NIL)?;

        // For decisions about initial bar lines, what matters is the
        // lifetime of the Timing context.  The Bar_engraver's local context
        // could be an ossia staff or other late-created staff, in which
        // cases we allow initial bar lines.
        //
        // TODO upstream: Gould says that "most editions do not include an
        // initial barline through the cue stave" (Behind Bars, p. 497).
        if let Some(timing) = find_context_above(Some(tr.context()), sym!("Timing"), "")? {
            self.first_time.set(timing.init_mom().compare(timing.now_mom()) != Ordering::Less);
        }
        Ok(())
    }

    fn start_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        // currentBarLine is reset here rather than in
        // stop_translation_timestep so that other engravers can use it
        // during stop_translation_timestep.
        if self.bar.get().is_some() {
            self.bar.set(None);
            tr.context().set_property(sym!("currentBarLine"), Value::NIL)?;
        }
        Ok(())
    }

    // At the start of a piece, we don't print any repeat bars.
    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        // If whichBar is set, use it.  It was probably set with \bar, but
        // it might have been set with the deprecated \set Timing.whichBar
        // or a Scheme equivalent.
        let wb = tr.get_property(sym!("whichBar"));
        let glyphs = if wb.is_string() {
            Value::list(&[wb])
        } else {
            // Consider automatic bars.
            let mut observations = self.observations.get();
            if !self.first_time.get() || to_bool(tr.get_property(sym!("printInitialRepeatBar"))) {
                let repeat_commands = tr.get_property(sym!("repeatCommands"));
                for mut command in repeat_commands.iter() {
                    let mut options = Value::NIL;
                    if let Some(p) = command.as_pair() {
                        // (command option...)
                        options = p.cdr();
                        command = p.car();
                    }

                    if command == sym!("end-repeat") {
                        let ret_count = count_option(options, 1);
                        if ret_count >= 1 || to_bool(tr.get_property(sym!("printTrivialVoltaRepeats"))) {
                            observations.repeat_end = true;
                        }
                    } else if command == sym!("start-repeat") {
                        let rep_count = count_option(options, 2);
                        if rep_count >= 2 || to_bool(tr.get_property(sym!("printTrivialVoltaRepeats"))) {
                            observations.repeat_start = true;
                        }
                    }
                }
            } else {
                observations.repeat_end = false;
                observations.repeat_start = false;
                self.underlying_repeat_heard.set(false);
            }
            self.observations.set(observations);

            if observations.repeat_start || observations.repeat_end || observations.segno {
                self.underlying_repeat_heard.set(true);
            }

            Value::list(&self.calc_bar_type(tr)?)
        };

        let calc_name = lily!("bar-line::calc-glyph-name-for-direction");
        self.glyph.set(apply(calc_name, &[glyphs, CENTER.to_value()])?);
        self.glyph_left.set(apply(calc_name, &[glyphs, LEFT.to_value()])?);
        self.glyph_right.set(apply(calc_name, &[glyphs, RIGHT.to_value()])?);
        self.has_any_glyph.set(self.glyph.get().is_string() || self.glyph_left.get().is_string() || self.glyph_right.get().is_string());

        // This needs to be in pre-process-music so other engravers can
        // notice a break won't be allowed (unless forced) at process-music
        // stage.  That allows some of them to efficiently skip processing
        // that is only needed at potential break points.
        if !self.has_any_glyph.get() && to_bool(tr.get_property(sym!("forbidBreakBetweenBarLines"))) {
            tr.find_score_context()?.set_property(sym!("forbidBreak"), Value::TRUE)?;
        }
        Ok(())
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.has_any_glyph.get() {
            // TODO upstream: we have events in most cases (not for manual
            // repeats), so it would be nice to provide a cause here.
            let bar = make_item(tr, "BarLine", Value::NIL)?;
            self.bar.set(Some(bar));

            for (prop, glyph) in [
                (sym!("glyph"), self.glyph.get()),
                (sym!("glyph-left"), self.glyph_left.get()),
                (sym!("glyph-right"), self.glyph_right.get()),
            ] {
                if !equal(glyph, bar.get_property(prop)?) {
                    bar.set_property(prop, glyph)?;
                }
            }

            tr.context().set_property(sym!("currentBarLine"), bar.grob().self_scm())?;
        }
        Ok(())
    }

    fn process_acknowledged(&self, _tr: &'static Translator) -> R<()> {
        let spanners = std::mem::take(&mut *self.spanners.borrow_mut());
        if let Some(bar) = self.bar.get() {
            for sp in spanners {
                sp.set_bound(RIGHT, bar.grob())?;
            }
        }
        Ok(())
    }

    // Lines may only be broken if there is a bar line in all staves.
    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.glyph.set(Value::NIL);
        self.glyph_left.set(Value::NIL);
        self.glyph_right.set(Value::NIL);
        self.first_time.set(false);
        self.has_any_glyph.set(false);
        self.observations.set(Observations::default());

        self.caesura_ev.set(None);
        self.fine_heard.set(false);
        self.section_heard.set(false);
        self.underlying_repeat_heard.set(false);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Bar_engraver", listeners(), BarEngraver::create);
}
