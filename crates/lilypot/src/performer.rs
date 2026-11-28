//! The base of performers and their translator groups
//! (lily/performer.cc, lily/performer-group.cc, lily/score-performer.cc,
//! lily/audio-element-info.cc).
//!
//! A performer is a `TranslatorImpl` whose `is_performer` returns true and
//! `is_layout` false; it announces the audio elements it creates with
//! [`announce`] and hears about those of other performers through
//! `acknowledge_audio_element`.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::{Context, find_top_context};
use crate::geometry::UP;
use crate::listener::Listener;
use crate::midi::audio::{AudioColumn, AudioElementRef};
use crate::midi::performance::Performance;
use crate::moment::Moment;
use crate::prob::{Prob, as_stream_event};
use crate::scm::to_bool;
use crate::translator::{Translator, TranslatorMethod};
use crate::translator_group::{
    TranslatorGroup, TranslatorGroupImpl, as_translator_group, precomputed_recurse_over_translators, recurse_over_translators,
    register_translator_group,
};
use crate::{callback, warn};

/// An audio element with the event that caused it and the performer that
/// created it.
#[derive(Clone, Copy)]
pub struct AudioElementInfo {
    pub elem: AudioElementRef,
    pub event: Option<&'static Prob>,
    pub origin_trans: Option<&'static Translator>,
}

impl AudioElementInfo {
    pub fn new(elem: impl Into<AudioElementRef>, event: Option<&'static Prob>) -> AudioElementInfo {
        AudioElementInfo { elem: elem.into(), event, origin_trans: None }
    }

    /// The contexts from the origin performer's up to (not including)
    /// the context of `end`.
    pub fn origin_contexts(&self, end: &Translator) -> Vec<&'static Context> {
        let mut r = Vec::new();
        let mut t = self.origin_trans.map(Translator::context);
        while let Some(c) = t {
            r.push(c);
            t = c.get_parent().filter(|p| !std::ptr::eq(*p, end.context()));
        }
        r
    }
}

/// The performer group of the translator's context (`Performer::get_group`).
pub fn performer_group(tr: &Translator) -> Option<(&'static TranslatorGroup, &'static PerformerGroup)> {
    let tg = tr.get_group()?;
    Some((tg, tg.downcast::<PerformerGroup>()?))
}

/// Announces an audio element to the performers of this context and of
/// the contexts above (`Performer::announce_element`).
pub fn announce_element(tr: &'static Translator, mut info: AudioElementInfo) {
    if info.origin_trans.is_none() {
        info.origin_trans = Some(tr);
    }
    match performer_group(tr) {
        Some((tg, group)) => group.announce_element(tg, info),
        None => warn::programming_error("performer outside of a performer group", ""),
    }
}

/// Announces a newly created audio element caused by `cause`
/// (`Performer::announce<T>`); returns the element.
pub fn announce<T: Into<AudioElementRef> + Copy>(tr: &'static Translator, cause: Option<&'static Prob>, elem: T) -> T {
    announce_element(tr, AudioElementInfo::new(elem, cause));
    elem
}

/// State of a `Score_performer`.
struct ScoreData {
    performance: Cell<Option<&'static Performance>>,
    audio_column: Cell<Option<&'static AudioColumn>>,
    skipping: Cell<bool>,
    skip_last_mom: Cell<Moment>,
    offset_mom: Cell<Moment>,
}

/// `Performer_group`, and `Score_performer` when `score` is set.
pub struct PerformerGroup {
    announce_infos: RefCell<Vec<AudioElementInfo>>,
    score: Option<ScoreData>,
}

fn group_of(target: Value) -> Option<(&'static TranslatorGroup, &'static PerformerGroup)> {
    let tg = as_translator_group(target)?;
    Some((tg, tg.downcast::<PerformerGroup>()?))
}

/// `GET_LISTENER (score_performer, method)`.
macro_rules! score_listener {
    ($tg:expr, $name:literal, $method:ident) => {
        Listener::make(
            callback!($name, |target, ev| match group_of(target) {
                Some((tg, group)) => group.$method(tg, ev),
                None => Ok(()),
            }),
            $tg.value(),
        )
    };
}

impl PerformerGroup {
    fn new_group() -> Box<dyn TranslatorGroupImpl> {
        Box::new(PerformerGroup { announce_infos: RefCell::new(Vec::new()), score: None })
    }

    fn new_score() -> Box<dyn TranslatorGroupImpl> {
        Box::new(PerformerGroup {
            announce_infos: RefCell::new(Vec::new()),
            score: Some(ScoreData {
                performance: Cell::new(None),
                audio_column: Cell::new(None),
                skipping: Cell::new(false),
                skip_last_mom: Cell::new(Moment::ZERO),
                offset_mom: Cell::new(Moment::ZERO),
            }),
        })
    }

    /// The performance being built; only a score performer has one.
    pub fn performance(&self) -> Option<&'static Performance> {
        self.score.as_ref().and_then(|s| s.performance.get())
    }

    pub fn announce_element(&self, tg: &'static TranslatorGroup, info: AudioElementInfo) {
        self.announce_infos.borrow_mut().push(info);
        if let Some(score) = &self.score {
            let performance = score.performance.get().expect("score performer without performance");
            if let Some(staff) = info.elem.as_staff() {
                performance.audio_staffs.borrow_mut().push(staff);
            }
            performance.add_element(info.elem, info.event);
            return;
        }
        let parent = tg.context().and_then(Context::get_parent).and_then(Context::implementation);
        if let Some(parent_tg) = parent
            && let Some(parent_group) = parent_tg.downcast::<PerformerGroup>()
        {
            parent_group.announce_element(parent_tg, info);
        }
    }

    fn acknowledge_audio_elements(&self, tg: &'static TranslatorGroup) -> R<()> {
        if let Some(score) = &self.score {
            let column = score.audio_column.get().expect("score performer without audio column");
            let infos = self.announce_infos.borrow().clone();
            for info in infos {
                if let Some(item) = info.elem.as_item() {
                    column.add_audio_item(item);
                }
            }
        }
        // Acknowledging may announce further elements, which are handled
        // in the same pass.
        let mut j = 0;
        loop {
            let Some(info) = self.announce_infos.borrow().get(j).copied() else { break };
            for t in tg.translators() {
                let is_origin = info.origin_trans.is_some_and(|o| std::ptr::eq(o, t));
                if t.implementation().is_performer() && !is_origin {
                    t.implementation().acknowledge_audio_element(t, info)?;
                }
            }
            j += 1;
        }
        Ok(())
    }

    /// Lets the performers of the contexts below, then of this context,
    /// acknowledge the elements announced during this time step.
    pub fn do_announces(&self, tg: &'static TranslatorGroup) -> R<()> {
        if let Some(context) = tg.context() {
            for c in context.children() {
                if let Some(child_tg) = c.implementation()
                    && let Some(group) = child_tg.downcast::<PerformerGroup>()
                {
                    group.do_announces(child_tg)?;
                }
            }
        }
        while !self.announce_infos.borrow().is_empty() {
            self.acknowledge_audio_elements(tg)?;
            self.announce_infos.borrow_mut().clear();
        }
        Ok(())
    }

    fn score(&self) -> &ScoreData {
        self.score.as_ref().expect("score performer")
    }

    fn prepare(&self, tg: &'static TranslatorGroup, sev: Value) -> R<()> {
        let Some(m) = as_stream_event(sev).and_then(|ev| ev.get_property(sym!("moment")).downcast::<Moment>()) else {
            return Ok(());
        };
        let column = AudioColumn::new(*m);
        self.score().audio_column.set(Some(column));
        self.announce_element(tg, AudioElementInfo::new(column, None));
        let context = tg.context().expect("connected translator group");
        precomputed_recurse_over_translators(context, TranslatorMethod::StartTranslationTimestep, UP)
    }

    fn finish(&self, tg: &'static TranslatorGroup, _sev: Value) -> R<()> {
        let context = tg.context().expect("connected translator group");
        let use_ports = context.get_property(sym!("midiChannelMapping")) == sym!("voice");
        self.score().performance.get().expect("performance").ports.set(use_ports);
        recurse_over_translators(context, &|tr| tr.finalize(), &|tg| tg.finalize(), UP)
    }

    fn one_time_step(&self, tg: &'static TranslatorGroup, _sev: Value) -> R<()> {
        let score = self.score();
        let context = tg.context().expect("connected translator group");
        // There is no column yet when prepare has not been called, which
        // happens when an iterator implicitly creates the Score context,
        // as in `\score { { | c4 c c c } \midi { } }`.
        let column = match score.audio_column.get() {
            Some(c) => c,
            None => {
                let c = AudioColumn::new(context.now_mom());
                score.audio_column.set(Some(c));
                c
            }
        };

        if to_bool(context.get_property(sym!("skipTypesetting"))) {
            if !score.skipping.get() {
                score.skipping.set(true);
            } else {
                score.offset_mom.set(score.offset_mom.get() - (column.when() - score.skip_last_mom.get()));
                context.set_property(sym!("midiSkipOffset"), score.offset_mom.get().to_value())?;
            }
            score.skip_last_mom.set(column.when());
            column.offset_when(score.offset_mom.get());
        } else {
            if score.skipping.get() {
                score.offset_mom.set(score.offset_mom.get() - (column.when() - score.skip_last_mom.get()));
                context.set_property(sym!("midiSkipOffset"), score.offset_mom.get().to_value())?;
                score.skipping.set(false);
            }
            column.offset_when(score.offset_mom.get());
            precomputed_recurse_over_translators(context, TranslatorMethod::PreProcessMusic, UP)?;
            precomputed_recurse_over_translators(context, TranslatorMethod::ProcessMusic, UP)?;
            self.do_announces(tg)?;
        }
        precomputed_recurse_over_translators(context, TranslatorMethod::StopTranslationTimestep, UP)
    }
}

// Each listener is built at one place only: listeners made from different
// expansions of `callback!` would not compare equal, and could not be removed.
fn finish_listener(tg: &'static TranslatorGroup) -> Value {
    score_listener!(tg, "Score_performer::finish", finish)
}

fn one_time_step_listener(tg: &'static TranslatorGroup) -> Value {
    score_listener!(tg, "Score_performer::one_time_step", one_time_step)
}

fn prepare_listener(tg: &'static TranslatorGroup) -> Value {
    score_listener!(tg, "Score_performer::prepare", prepare)
}

impl TranslatorGroupImpl for PerformerGroup {
    fn class_name(&self) -> &'static str {
        if self.score.is_some() { "Score_performer" } else { "Performer_group" }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_performer_group(&self) -> bool {
        true
    }

    fn connect_to_context(&self, tg: &'static TranslatorGroup, c: &'static Context) -> R<()> {
        tg.base_connect_to_context(c)?;
        if self.score.is_some() {
            let d = find_top_context(c).event_source();
            d.add_listener(one_time_step_listener(tg), sym!("OneTimeStep"));
            d.add_listener(prepare_listener(tg), sym!("Prepare"));
            d.add_listener(finish_listener(tg), sym!("Finish"));
        }
        Ok(())
    }

    fn disconnect_from_context(&self, tg: &'static TranslatorGroup) -> R<()> {
        if self.score.is_some()
            && let Some(context) = tg.context()
        {
            let d = find_top_context(context).event_source();
            d.remove_listener(one_time_step_listener(tg), sym!("OneTimeStep"));
            d.remove_listener(prepare_listener(tg), sym!("Prepare"));
            d.remove_listener(finish_listener(tg), sym!("Finish"));
        }
        tg.base_disconnect_from_context()
    }

    fn initialize(&self, tg: &'static TranslatorGroup) -> R<()> {
        if let Some(score) = &self.score {
            let context = tg.context().expect("connected translator group");
            let performance = Performance::new(false);
            score.performance.set(Some(performance));
            context.set_property(sym!("output"), performance.value())?;
            performance.midi.set(Some(context.get_output_def()));
        }
        Ok(())
    }
}

pub(crate) fn init() {
    register_translator_group("Performer_group", PerformerGroup::new_group);
    register_translator_group("Score_performer", PerformerGroup::new_score);
}
