//! Translators turn stream events into output: engravers into grobs,
//! performers into audio elements (lily/translator.cc,
//! lily/translator-scheme.cc, lily/include/translator.icc).
//!
//! Upstream has one C++ class per translator, derived from `Translator`.
//! Here `Translator` is the Scheme-visible object and the behaviour of a
//! particular class is a `TranslatorImpl` it owns.  A concrete translator
//! is a struct with its state in `Cell`s; its methods receive the
//! `Translator` they belong to (for `context ()`, `self_scm ()`, …).
//!
//! Upstream skips calling the per-timestep methods a class does not
//! override ("precomputed method bindings").  Here every translator has
//! all of them, defaulting to doing nothing, and all are called: the
//! order of calls among translators is the same.

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{Object, R, Value, intern, prim, sym};

use crate::context::{Context, context_arg, find_context_above, find_global_context};
use crate::geometry::Direction;
use crate::moment::Moment;
use crate::output_def::OutputDef;
use crate::prob::Prob;
use crate::scm::type_error;
use crate::translator_group::TranslatorGroup;
use crate::{translator_ctors, warn};

/// The per-timestep methods, in the order of upstream's
/// `Translator_precompute_index`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranslatorMethod {
    StartTranslationTimestep,
    StopTranslationTimestep,
    PreProcessMusic,
    ProcessMusic,
    ProcessAcknowledged,
}

/// The behaviour of one translator class.  All methods default to what
/// the `Translator` base class does.
pub trait TranslatorImpl: 'static {
    /// The upstream class name, e.g. `Timing_translator`.
    fn class_name(&self) -> &'static str;
    fn as_any(&self) -> &dyn Any;

    fn must_be_last(&self) -> bool {
        false
    }
    /// Whether the translator may be used in MIDI output (performer
    /// groups); false for engravers.
    fn is_midi(&self) -> bool {
        true
    }
    /// Whether the translator may be used in layout output (engraver
    /// groups); false for performers.
    fn is_layout(&self) -> bool {
        true
    }

    fn connect_to_context(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn initialize(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn finalize(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn disconnect_from_context(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }

    /// Called once each moment, before any user information (property
    /// settings, events) enters the translators.
    fn start_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn pre_process_music(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn process_music(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }
    fn process_acknowledged(&self, _tr: &'static Translator) -> R<()> {
        Ok(())
    }

    /// Alist of `(event-class . callback)`; a callback takes the
    /// translator and the event.  Later registrations come first.
    fn listener_list(&self) -> Value {
        Value::NIL
    }

    /// Whether this is an engraver (`dynamic_cast<Engraver *>`).
    fn is_engraver(&self) -> bool {
        false
    }

    /// Whether this is a performer (`dynamic_cast<Performer *>`).
    fn is_performer(&self) -> bool {
        false
    }

    /// Performers only: called for every audio element announced in the
    /// translator's context or below by another translator.
    fn acknowledge_audio_element(&self, _tr: &'static Translator, _info: crate::performer::AudioElementInfo) -> R<()> {
        Ok(())
    }

    /// The callback acknowledging grobs with interface `sym` when they
    /// are announced (`START`) or end (`STOP`); undefined if there is none.
    fn get_acknowledger(&self, _sym: Value, _start_end: Direction) -> Value {
        Value::UNDEFINED
    }
}

pub struct Translator {
    me: Cell<Value>,
    context: &'static Context,
    imp: Box<dyn TranslatorImpl>,
}

impl Object for Translator {
    fn type_name(&self) -> &'static str {
        "Translator"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Translator {} >", self.class_name()));
    }
}

pub fn as_translator(v: Value) -> Option<&'static Translator> {
    v.downcast::<Translator>()
}

/// `LY_ASSERT_SMOB (Translator, v, pos)`.
pub fn translator_arg(subr: &str, pos: usize, v: Value) -> R<&'static Translator> {
    match as_translator(v) {
        Some(t) => Ok(t),
        None => type_error(subr, pos, v, "Translator"),
    }
}

impl Translator {
    pub fn new(context: &'static Context, imp: Box<dyn TranslatorImpl>) -> &'static Translator {
        let v = Value::foreign(Translator { me: Cell::new(Value::FALSE), context, imp });
        let t = v.downcast::<Translator>().expect("translator");
        t.me.set(v);
        t
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    pub fn context(&self) -> &'static Context {
        self.context
    }

    pub fn class_name(&self) -> &'static str {
        self.imp.class_name()
    }

    pub fn implementation(&self) -> &dyn TranslatorImpl {
        self.imp.as_ref()
    }

    /// The concrete translator, if it is a `T`.
    pub fn downcast<T: TranslatorImpl>(&self) -> Option<&T> {
        self.imp.as_any().downcast_ref::<T>()
    }

    pub fn now_mom(&self) -> Moment {
        self.context.now_mom()
    }

    pub fn get_output_def(&self) -> &'static OutputDef {
        self.context.get_output_def()
    }

    pub fn get_group(&self) -> Option<&'static TranslatorGroup> {
        self.context.implementation()
    }

    /// The value of a context property, searching enclosing contexts.
    pub fn get_property(&self, sym: Value) -> Value {
        self.context.get_property(sym)
    }

    pub fn find_global_context(&self) -> &'static Context {
        find_global_context(self.context)
    }

    /// The Score context above.  Upstream aborts if there is none.
    pub fn find_score_context(&self) -> R<&'static Context> {
        match find_context_above(Some(self.context), sym!("Score"), "")? {
            Some(score) => Ok(score),
            None => {
                warn::programming_error("no score context", "");
                lilypot_scheme::error::misc("find_score_context", "no score context", &[])
            }
        }
    }

    /// Upstream keeps heard events alive through the translator group;
    /// nothing is ever collected here.
    pub fn protect_event(&self, _ev: Value) {}

    pub fn must_be_last(&self) -> bool {
        self.imp.must_be_last()
    }

    pub fn is_midi(&self) -> bool {
        self.imp.is_midi()
    }

    pub fn is_layout(&self) -> bool {
        self.imp.is_layout()
    }

    pub fn connect_to_context(&'static self) -> R<()> {
        self.imp.connect_to_context(self)
    }

    pub fn initialize(&'static self) -> R<()> {
        self.imp.initialize(self)
    }

    pub fn finalize(&'static self) -> R<()> {
        self.imp.finalize(self)
    }

    pub fn disconnect_from_context(&'static self) -> R<()> {
        self.imp.disconnect_from_context(self)
    }

    pub fn call_method(&'static self, method: TranslatorMethod) -> R<()> {
        match method {
            TranslatorMethod::StartTranslationTimestep => self.imp.start_translation_timestep(self),
            TranslatorMethod::StopTranslationTimestep => self.imp.stop_translation_timestep(self),
            TranslatorMethod::PreProcessMusic => self.imp.pre_process_music(self),
            TranslatorMethod::ProcessMusic => self.imp.process_music(self),
            TranslatorMethod::ProcessAcknowledged => self.imp.process_acknowledged(self),
        }
    }

    pub fn get_listener_list(&self) -> Value {
        self.imp.listener_list()
    }

    pub fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        self.imp.get_acknowledger(sym, start_end)
    }
}

/// The event class symbol for the name used in `ADD_LISTENER`, e.g.
/// `time_signature` gives `time-signature-event`.
pub fn event_class_symbol(ev_class: &str) -> Value {
    intern(&format!("{}-event", ev_class.replace('_', "-")))
}

/// The description alist of a translator class
/// (`Translator::static_translator_description`).
pub fn static_translator_description(grobs: &str, desc: &str, listener_list: Value, read: &str, write: &str) -> Value {
    let symbols = |s: &str| Value::list(&s.split_whitespace().map(intern).collect::<Vec<_>>());
    let mut accepted = Value::NIL;
    for entry in listener_list.iter() {
        if let Some(e) = entry.as_pair() {
            accepted = Value::cons(e.car(), accepted);
        }
    }
    Value::list(&[
        Value::cons(sym!("properties-written"), symbols(write)),
        Value::cons(sym!("properties-read"), symbols(read)),
        Value::cons(sym!("events-accepted"), accepted),
        Value::cons(sym!("description"), Value::str(desc)),
        Value::cons(sym!("grobs-created"), symbols(grobs)),
    ])
}

/// The length of an event; zero if it has none.
pub fn get_event_length(e: &Prob) -> Moment {
    Moment::from_value(e.get_property(sym!("length")), Moment::ZERO)
}

/// The length of an event happening at `now`: in grace time, the whole
/// length counts as grace time.
pub fn get_event_length_at(e: &Prob, now: Moment) -> Moment {
    let mut len = get_event_length(e);
    if !now.grace_part.is_zero() {
        len.grace_part = len.main_part;
        len.main_part = crate::rational::Rational::ZERO;
    }
    len
}

/// The creator of a native translator class: a procedure taking a
/// context and returning a new translator (`Translator_creator`).
pub struct TranslatorCreator {
    allocate: fn(&'static Context) -> R<Box<dyn TranslatorImpl>>,
}

impl Object for TranslatorCreator {
    fn type_name(&self) -> &'static str {
        "Translator_creator"
    }
    fn apply(&self, this: Value, args: &[Value]) -> Option<R> {
        let &[ctx] = args else {
            return Some(lilypot_scheme::error::wrong_num_args(this));
        };
        Some((|| {
            let context = context_arg("call", 1, ctx)?;
            Ok(Translator::new(context, (self.allocate)(context)?).value())
        })())
    }
    fn is_procedure(&self) -> bool {
        true
    }
}

/// Registers a native translator class (`ADD_TRANSLATOR`).  The
/// documentation comes from the table extracted from upstream.
pub fn add_translator(name: &str, listener_list: Value, allocate: fn(&'static Context) -> R<Box<dyn TranslatorImpl>>) {
    let Some(&(_, desc, grobs, read, write, _)) = crate::translator_data::TRANSLATORS.iter().find(|t| t.0 == name) else {
        panic!("translator {name} is not declared upstream");
    };
    let creator = Value::foreign(TranslatorCreator { allocate });
    translator_ctors::add_translator_creator(creator, intern(name), static_translator_description(grobs, desc, listener_list, read, write));
}

/// Builds the listener list of a translator class from pairs of an event
/// name (as in `ADD_LISTENER`, e.g. `time_signature`) and a method
/// `fn(&self, &'static Translator, &'static Prob) -> R<()>`.  The list is
/// built once per class; as upstream, later entries come first.
///
/// ```ignore
/// fn listener_list(&self) -> Value {
///     translator_listeners!(TimingTranslator, "Timing_translator";
///         "bar" => listen_bar, "fine" => listen_fine)
/// }
/// ```
#[macro_export]
macro_rules! translator_listeners {
    ($ty:ty, $class:literal; $($event:literal => $method:ident),* $(,)?) => {{
        thread_local! {
            static LISTENERS: ::std::cell::Cell<Option<::lilypot_scheme::Value>> = const { ::std::cell::Cell::new(None) };
        }
        LISTENERS.with(|cache| match cache.get() {
            Some(v) => v,
            None => {
                let mut list = ::lilypot_scheme::Value::NIL;
                $(
                    let callback = $crate::callback!(concat!($class, "::", stringify!($method)), |target, event| {
                        let tr = $crate::translator::translator_arg("trampoline", 1, target)?;
                        let Some(ev) = $crate::prob::as_stream_event(event) else {
                            return $crate::scm::type_error("trampoline", 2, event, "Stream_event");
                        };
                        match tr.downcast::<$ty>() {
                            Some(me) => {
                                tr.protect_event(event);
                                me.$method(tr, ev)
                            }
                            None => $crate::scm::type_error("trampoline", 1, target, $class),
                        }
                    });
                    list = ::lilypot_scheme::Value::cons(
                        ::lilypot_scheme::Value::cons($crate::translator::event_class_symbol($event), callback),
                        list,
                    );
                )*
                cache.set(Some(list));
                list
            }
        })
    }};
}

pub(crate) fn init() {
    prim!("ly:translator?", 1, 0, false, |a| Ok(Value::bool(as_translator(a[0]).is_some())));
    // lily/stream-event-scheme.cc; here because of get_event_length.
    prim!("ly:event-length", 1, 1, false, |a| {
        let Some(ev) = crate::prob::as_stream_event(a[0]) else { return type_error("ly_event_length", 1, a[0], "Stream_event") };
        let len = match a.get(1).copied().filter(|v| !v.is_undefined()) {
            None => get_event_length(ev),
            Some(m) => match m.downcast::<Moment>() {
                Some(mom) => get_event_length_at(ev, *mom),
                None => return type_error("ly_event_length", 2, m, "Moment"),
            },
        };
        Ok(len.to_value())
    });
    prim!("ly:translator-context", 1, 0, false, |a| Ok(translator_arg("ly_translator_context", 1, a[0])?.context().value()));
}
