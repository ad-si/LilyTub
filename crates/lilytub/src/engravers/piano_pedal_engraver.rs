//! lily/piano-pedal-engraver.cc
//!
//! TODO upstream: junk hardcoded sustain/sostenuto/una_corda distinction;
//! softcode using (list (sustain-event SustainPedal PianoPedalBracket) ... ).
//! Try to use same engraver for dynamics.

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, error, intern, sym};

use crate::context::Context;
use crate::engraver::{announce_end_grob, make_item, make_spanner};
use crate::engravers::piano_pedal_align_engraver::{NUM_PEDAL_TYPES, SOSTENUTO, SUSTAIN, UNA_CORDA};
use crate::geometry::{CENTER, Direction, LEFT, RIGHT};
use crate::grob::{Grob, Item, Spanner};
use crate::prob::{Prob, assign_event_once};
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{translator_listeners, warn};

/// Symbols and strings for one pedal type (upstream precalculates them in
/// `init_pedal_types`).
struct PedalTypeInfo {
    /// FooBar
    base_name: &'static str,
    style_sym: Value,
    strings_sym: Value,
    pedal_str: String,
}

impl PedalTypeInfo {
    fn new(t: usize) -> PedalTypeInfo {
        // `pedal_type_name`; the event class symbol made from
        // `pedal_type_ident` is not used anywhere upstream.
        let base_name = match t {
            SOSTENUTO => "Sostenuto",
            SUSTAIN => "Sustain",
            UNA_CORDA => "UnaCorda",
            _ => unreachable!("unknown pedal type"),
        };
        PedalTypeInfo {
            base_name,
            style_sym: intern(&format!("pedal{base_name}Style")),
            strings_sym: intern(&format!("pedal{base_name}Strings")),
            pedal_str: format!("{base_name}Pedal"),
        }
    }
}

struct PedalInfo {
    type_: PedalTypeInfo,
    /// Event for currently running pedal.
    current_bracket_ev: Cell<Option<&'static Prob>>,
    /// Event for currently starting pedal (necessary? distinct from
    /// current_bracket_ev, since that is only necessary for brackets, not
    /// for text style).
    start_ev: Cell<Option<&'static Prob>>,
    /// Events that were found in this timestep: START and STOP.
    event_drul: [Cell<Option<&'static Prob>>; 2],
    item: Cell<Option<Item>>,
    /// A single portion of a pedal bracket.
    bracket: Cell<Option<Spanner>>,
    finished_bracket: Cell<Option<Spanner>>,
}

const START_IDX: usize = 0;
const STOP_IDX: usize = 1;

impl PedalInfo {
    fn new(t: usize) -> PedalInfo {
        PedalInfo {
            type_: PedalTypeInfo::new(t),
            current_bracket_ev: Cell::new(None),
            start_ev: Cell::new(None),
            event_drul: [Cell::new(None), Cell::new(None)],
            item: Cell::new(None),
            bracket: Cell::new(None),
            finished_bracket: Cell::new(None),
        }
    }
}

pub struct PianoPedalEngraver {
    info_list: [PedalInfo; NUM_PEDAL_TYPES],
}

impl PianoPedalEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(PianoPedalEngraver { info_list: [PedalInfo::new(SOSTENUTO), PedalInfo::new(SUSTAIN), PedalInfo::new(UNA_CORDA)] }))
    }

    fn listen(&self, t: usize, ev: &'static Prob) -> R<()> {
        let d = Direction::from_value(ev.get_property(sym!("span-direction")));
        if d == CENTER {
            // `Drul_array::at` asserts.
            return error::misc("Piano_pedal_engraver", "pedal event without span-direction", &[]);
        }
        assign_event_once(&self.info_list[t].event_drul[usize::from(d > CENTER)], ev);
        Ok(())
    }

    fn listen_sostenuto(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.listen(SOSTENUTO, ev)
    }

    fn listen_sustain(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.listen(SUSTAIN, ev)
    }

    fn listen_una_corda(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.listen(UNA_CORDA, ev)
    }

    fn create_text_grobs(&self, tr: &'static Translator, p: &PedalInfo, mixed: bool) -> R<()> {
        let mut s = Value::NIL;
        let strings = tr.get_property(p.type_.strings_sym);
        let start = p.event_drul[START_IDX].get();
        let stop = p.event_drul[STOP_IDX].get();

        // `scm_ilength`
        let length = strings.list_len().map_or(-1, |n| n as i64);
        if length < 3 {
            let m = start.or(stop);

            let msg = format!("expect 3 strings for piano pedals, found: {length}");
            match m {
                Some(m) => m.warning(&msg),
                None => warn::warning(&msg, ""),
            }

            return Ok(());
        }

        if let Some(stop) = stop
            && start.is_some()
        {
            if !mixed {
                if p.start_ev.get().is_none() {
                    stop.warning(&format!("cannot find start of piano pedal: `{}'", p.type_.base_name));
                } else {
                    s = strings.cdr()?.car()?;
                }
                p.start_ev.set(start);
            }
        } else if let Some(stop) = stop {
            if !mixed {
                if p.start_ev.get().is_none() {
                    stop.warning(&format!("cannot find start of piano pedal: `{}'", p.type_.base_name));
                } else {
                    s = strings.cdr()?.cdr()?.car()?;
                }
                p.start_ev.set(None);
            }
        } else if start.is_some() {
            p.start_ev.set(start);
            s = strings.car()?;
        }

        if s.is_string() {
            // One of the two events is there, or process_music would not
            // have called.
            let cause = start.or(stop).expect("pedal event");
            let item = make_item(tr, &p.type_.pedal_str, cause.value())?;
            p.item.set(Some(item));

            item.set_property(sym!("text"), s)?;
        }

        if !mixed {
            p.event_drul[START_IDX].set(None);
            p.event_drul[STOP_IDX].set(None);
        }
        Ok(())
    }

    fn create_bracket_grobs(&self, tr: &'static Translator, p: &PedalInfo, mixed: bool) -> R<()> {
        if p.bracket.get().is_none()
            && let Some(stop) = p.event_drul[STOP_IDX].get()
        {
            let msg = format!("cannot find start of piano pedal bracket: `{}'", p.type_.base_name);
            stop.warning(&msg);
            p.event_drul[STOP_IDX].set(None);
        }

        if let Some(stop) = p.event_drul[STOP_IDX].get() {
            if p.finished_bracket.get().is_some() {
                // Upstream asserts.
                return error::misc("Piano_pedal_engraver::create_bracket_grobs", "pedal bracket finished twice", &[]);
            }
            let bracket = p.bracket.get().expect("a stop event is only kept for a running bracket");

            // Upstream uses the column without checking that there is one.
            let Some(cmc) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) else {
                return error::misc("Piano_pedal_engraver::create_bracket_grobs", "no musical column", &[]);
            };
            bracket.set_bound(RIGHT, cmc)?;

            // Set properties so that the stencil-creating function will know
            // whether the right edge should be flared ___/
            if p.event_drul[START_IDX].get().is_none() {
                let flare = bracket.get_property(sym!("bracket-flare"))?;
                if let Some(flare) = flare.as_pair() {
                    bracket.set_property(sym!("bracket-flare"), Value::cons(flare.car(), Value::int(0)))?;
                }
            }

            p.finished_bracket.set(Some(bracket));
            p.bracket.set(None);

            announce_end_grob(tr, bracket.grob(), stop.value())?;
            p.current_bracket_ev.set(None);
        }

        if let Some(start) = p.event_drul[START_IDX].get() {
            p.start_ev.set(Some(start));
            p.current_bracket_ev.set(Some(start));

            let bracket = make_spanner(tr, "PianoPedalBracket", start.value())?;
            p.bracket.set(Some(bracket));

            // Set properties so that the stencil-creating function will know
            // whether the left edge should be flared \___
            if p.finished_bracket.get().is_none() {
                let flare = bracket.get_property(sym!("bracket-flare"))?;
                bracket.set_property(sym!("bracket-flare"), Value::cons(Value::int(0), flare.cdr()?))?;
            }

            // Set this property for 'mixed style' pedals, Ped._______/\ , so
            // the stencil function will shorten the ____ line by the length
            // of the Ped. text.
            //
            // Mixed style: Store a pointer to the preceding text for use in
            // calculating the length of the line.  TODO upstream: WTF is
            // pedal-text not the bound of the object?
            if mixed && let Some(item) = p.item.get() {
                bracket.set_object(sym!("pedal-text"), item.self_scm());
            }
        }

        p.event_drul[START_IDX].set(None);
        p.event_drul[STOP_IDX].set(None);
        Ok(())
    }

    fn typeset_all(&self, tr: &'static Translator, p: &PedalInfo) -> R<()> {
        // Handle suicide.
        if p.finished_bracket.get().is_some_and(|b| !b.is_live()) {
            p.finished_bracket.set(None);
        }

        p.item.set(None);

        if let Some(finished) = p.finished_bracket.get() {
            if finished.get_bound(RIGHT)?.is_none() {
                // Upstream uses the column without checking that there is
                // one.
                let Some(cmc) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) else {
                    return error::misc("Piano_pedal_engraver::typeset_all", "no musical column", &[]);
                };
                finished.set_bound(RIGHT, cmc)?;
            }

            p.finished_bracket.set(None);
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(PianoPedalEngraver, "Piano_pedal_engraver";
        "sostenuto" => listen_sostenuto,
        "sustain" => listen_sustain,
        "una_corda" => listen_una_corda,
    )
}

impl TranslatorImpl for PianoPedalEngraver {
    fn class_name(&self) -> &'static str {
        "Piano_pedal_engraver"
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

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        for p in &self.info_list {
            if p.event_drul[STOP_IDX].get().is_some() || p.event_drul[START_IDX].get().is_some() {
                // Choose the appropriate grobs to add to the line spanner.
                // These can be text items or text-spanners.
                //
                // Upstream: "ugh, code dup, should read grob to create from
                // other property."
                //
                // bracket: |_________/\____|
                // text:    Ped.     *Ped.  *
                // mixed:   Ped. _____/\____|
                let style = tr.get_property(p.type_.style_sym);

                let mixed = style == sym!("mixed");
                let bracket = mixed || style == sym!("bracket");
                let text = mixed || style == sym!("text");

                if text && p.item.get().is_none() {
                    self.create_text_grobs(tr, p, mixed)?;
                }
                if bracket {
                    self.create_bracket_grobs(tr, p, mixed)?;
                }
            }
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        for p in &self.info_list {
            if p.bracket.get().is_some_and(|b| !b.is_live()) {
                p.bracket.set(None);
            }

            if let Some(bracket) = p.bracket.get() {
                let cc = tr.get_property(sym!("currentCommandColumn"));
                // Upstream uses the column without checking that there is
                // one.
                let Some(c) = Item::unsmob(cc) else {
                    return error::misc("Piano_pedal_engraver::finalize", "no command column", &[]);
                };
                bracket.set_bound(RIGHT, c.grob())?;

                p.finished_bracket.set(Some(bracket));
                p.bracket.set(None);
                self.typeset_all(tr, p)?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        for p in &self.info_list {
            self.typeset_all(tr, p)?;
            if let Some(bracket) = p.bracket.get()
                && bracket.get_bound(LEFT)?.is_none()
            {
                // Upstream uses the column without checking that there is
                // one.
                let Some(cmc) = Grob::unsmob(tr.get_property(sym!("currentMusicalColumn"))) else {
                    return error::misc("Piano_pedal_engraver::stop_translation_timestep", "no musical column", &[]);
                };
                bracket.set_bound(LEFT, cmc)?;
            }
        }

        for p in &self.info_list {
            p.event_drul[STOP_IDX].set(None);
            p.event_drul[START_IDX].set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Piano_pedal_engraver", listeners(), PianoPedalEngraver::create);
}
