//! A translator group holds the translators of one context
//! (lily/translator-group.cc, lily/translator-group-ctors.cc).
//!
//! Upstream derives `Engraver_group`, `Performer_group`, `Score_engraver`
//! and `Score_performer` from `Translator_group`; here the group is one
//! Scheme-visible object owning a `TranslatorGroupImpl` for the subclass.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{Object, R, Value, apply, display_string, prim, sym, write_string};

use crate::context::{Context, as_context};
use crate::geometry::{DOWN, Direction, UP};
use crate::listener::Listener;
use crate::prob::as_stream_event;
use crate::scheme_engraver::SchemeEngraver;
use crate::translator::{Translator, TranslatorMethod, as_translator};
use crate::{callback, translator_ctors, warn};

/// The behaviour of a subclass of `Translator_group`.  The defaults are
/// the base class.
pub trait TranslatorGroupImpl: 'static {
    fn class_name(&self) -> &'static str {
        "Translator_group"
    }
    fn as_any(&self) -> &dyn Any;

    /// Engraver groups keep only translators that work for layout.
    fn is_engraver_group(&self) -> bool {
        false
    }
    /// Performer groups keep only translators that work for MIDI.
    fn is_performer_group(&self) -> bool {
        false
    }

    fn connect_to_context(&self, tg: &'static TranslatorGroup, c: &'static Context) -> R<()> {
        tg.base_connect_to_context(c)
    }
    fn disconnect_from_context(&self, tg: &'static TranslatorGroup) -> R<()> {
        tg.base_disconnect_from_context()
    }
    fn initialize(&self, _tg: &'static TranslatorGroup) -> R<()> {
        Ok(())
    }
    fn finalize(&self, _tg: &'static TranslatorGroup) -> R<()> {
        Ok(())
    }
}

struct PlainGroup;

impl TranslatorGroupImpl for PlainGroup {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct TranslatorGroup {
    me: Cell<Value>,
    simple_trans_list: Cell<Value>,
    context: Cell<Option<&'static Context>>,
    imp: Box<dyn TranslatorGroupImpl>,
}

impl Object for TranslatorGroup {
    fn type_name(&self) -> &'static str {
        "Translator_group"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Translator_group {}{} >", self.class_name(), display_string(self.simple_trans_list.get())));
    }
}

pub fn as_translator_group(v: Value) -> Option<&'static TranslatorGroup> {
    v.downcast::<TranslatorGroup>()
}

type GroupConstructor = fn() -> Box<dyn TranslatorGroupImpl>;

thread_local! {
    static GROUP_TYPES: RefCell<Vec<(&'static str, GroupConstructor)>> = const { RefCell::new(Vec::new()) };
}

/// Makes a subclass available to context definitions as `\type "NAME"`.
pub fn register_translator_group(name: &'static str, constructor: GroupConstructor) {
    GROUP_TYPES.with(|t| t.borrow_mut().push((name, constructor)));
}

/// Creates the translator group of the type a context definition names.
pub fn get_translator_group(type_sym: Value) -> &'static TranslatorGroup {
    let name = type_sym.symbol_name().unwrap_or("");
    match GROUP_TYPES.with(|t| t.borrow().iter().find(|(n, _)| *n == name).map(|(_, c)| *c)) {
        Some(constructor) => TranslatorGroup::new(constructor()),
        None => warn::error(
            &format!(
                "Couldn't find translator type {} (should be Engraver_group, Performer_group, Score_engraver or Score_performer)",
                write_string(type_sym)
            ),
            "",
        ),
    }
}

impl TranslatorGroup {
    pub fn new(imp: Box<dyn TranslatorGroupImpl>) -> &'static TranslatorGroup {
        let v = Value::foreign(TranslatorGroup {
            me: Cell::new(Value::FALSE),
            simple_trans_list: Cell::new(Value::NIL),
            context: Cell::new(None),
            imp,
        });
        let tg = v.downcast::<TranslatorGroup>().expect("translator group");
        tg.me.set(v);
        tg
    }

    /// A group of the base class, as used for the global context.
    pub fn new_plain() -> &'static TranslatorGroup {
        TranslatorGroup::new(Box::new(PlainGroup))
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    pub fn class_name(&self) -> &'static str {
        self.imp.class_name()
    }

    pub fn implementation(&self) -> &dyn TranslatorGroupImpl {
        self.imp.as_ref()
    }

    /// The subclass data, if the group is a `T`.
    pub fn downcast<T: TranslatorGroupImpl>(&self) -> Option<&T> {
        self.imp.as_any().downcast_ref::<T>()
    }

    pub fn context(&self) -> Option<&'static Context> {
        self.context.get()
    }

    pub fn get_simple_trans_list(&self) -> Value {
        self.simple_trans_list.get()
    }

    pub fn translators(&self) -> Vec<&'static Translator> {
        self.translators_iter().collect()
    }

    /// The translators, walking the list as upstream does rather than
    /// copying it: this runs for every translator at every time step.
    pub fn translators_iter(&self) -> impl Iterator<Item = &'static Translator> + use<> {
        self.simple_trans_list.get().iter().filter_map(as_translator)
    }

    pub fn connect_to_context(&'static self, c: &'static Context) -> R<()> {
        self.imp.connect_to_context(self, c)
    }

    pub fn disconnect_from_context(&'static self) -> R<()> {
        self.imp.disconnect_from_context(self)
    }

    pub fn initialize(&'static self) -> R<()> {
        self.imp.initialize(self)
    }

    pub fn finalize(&'static self) -> R<()> {
        self.imp.finalize(self)
    }

    /// Upstream keeps events alive here until the group is disconnected;
    /// nothing is ever collected in this port.
    pub fn protect_event(&self, _ev: Value) {}

    fn create_child_listener(&self) -> Value {
        let callback = callback!("Translator_group::create_child_translator", |target, ev| match as_translator_group(target) {
            Some(tg) => tg.create_child_translator(ev),
            None => Ok(()),
        });
        Listener::make(callback, self.value())
    }

    /// `Translator_group::connect_to_context`.
    pub fn base_connect_to_context(&'static self, c: &'static Context) -> R<()> {
        if let Some(old) = self.context.get() {
            warn::programming_error(&format!("translator group is already connected to context {}", old.context_name()), "");
        }
        self.context.set(Some(c));
        c.event_source().add_listener(self.create_child_listener(), sym!("AnnounceNewContext"));
        let dispatcher = c.events_below();
        for tr in self.translators() {
            for entry in tr.get_listener_list().iter() {
                dispatcher.add_listener(Listener::make(entry.cdr()?, tr.value()), entry.car()?);
            }
            tr.connect_to_context()?;
        }
        Ok(())
    }

    /// `Translator_group::disconnect_from_context`.
    pub fn base_disconnect_from_context(&'static self) -> R<()> {
        let Some(context) = self.context.get() else { return Ok(()) };
        let dispatcher = context.events_below();
        for tr in self.translators() {
            tr.disconnect_from_context()?;
            for entry in tr.get_listener_list().iter() {
                dispatcher.remove_listener(Listener::make(entry.cdr()?, tr.value()), entry.car()?);
            }
        }
        context.event_source().remove_listener(self.create_child_listener(), sym!("AnnounceNewContext"));
        self.context.set(None);
        Ok(())
    }

    /// Creates the translators of a newly created child context;
    /// triggered by AnnounceNewContext events.
    fn create_child_translator(&'static self, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let cs = ev.get_property(sym!("context"));
        let Some(new_context) = as_context(cs) else { return Ok(()) };
        let def = new_context.context_def();
        let ops = new_context.get_definition_mods();

        let g = get_translator_group(def.translator_group_type());
        let mut trans_list: Vec<Value> = Vec::new();
        // Index after the last translator that had to be last (or was first).
        let mut tail = 0;
        for name in def.translator_names(ops).iter() {
            let mut trans = name;
            if trans.is_symbol() {
                trans = translator_ctors::get_translator_creator(trans);
            }
            if trans.is_procedure() {
                trans = apply(trans, &[cs])?;
            }
            if trans.is_list() {
                trans = Translator::new(new_context, Box::new(SchemeEngraver::new(trans))).value();
            }
            let Some(instance) = as_translator(trans) else {
                warn::warning(&format!("cannot find: `{}'", write_string(name)), "");
                continue;
            };
            if instance.must_be_last() || trans_list.is_empty() {
                trans_list.insert(tail, trans);
                tail += 1;
            } else {
                trans_list.insert(0, trans);
                tail += 1;
            }
        }

        // Filter unwanted translator types; needed for \with { \consists }.
        if g.imp.is_engraver_group() {
            trans_list.retain(|t| as_translator(*t).is_some_and(Translator::is_layout));
        } else if g.imp.is_performer_group() {
            trans_list.retain(|t| as_translator(*t).is_some_and(Translator::is_midi));
        }
        g.simple_trans_list.set(Value::list(&trans_list));

        new_context.set_implementation(Some(g));
        g.connect_to_context(new_context)?;
        recurse_over_translators(new_context, &|tr| tr.initialize(), &|tg| tg.initialize(), DOWN)
    }

    /// Calls one of the per-timestep methods on every translator.
    pub fn precomputed_translator_foreach(&self, method: TranslatorMethod) -> R<()> {
        for tr in self.translators_iter() {
            tr.call_method(method)?;
        }
        Ok(())
    }
}

/// Calls a per-timestep method on the translators of `c` and of all
/// contexts below; a context's own translators come first for DOWN and
/// last for UP.
pub fn precomputed_recurse_over_translators(c: &'static Context, method: TranslatorMethod, dir: Direction) -> R<()> {
    let tg = c.implementation();
    if let Some(tg) = tg.filter(|_| dir == DOWN) {
        tg.precomputed_translator_foreach(method)?;
    }
    for child in c.children_iter() {
        precomputed_recurse_over_translators(child, method, dir)?;
    }
    if let Some(tg) = tg.filter(|_| dir == UP) {
        tg.precomputed_translator_foreach(method)?;
    }
    Ok(())
}

/// Calls `tr_method` on every translator and `tg_method` on every
/// translator group in and below `c`.  For DOWN a group comes before its
/// translators and children; for UP after them.
pub fn recurse_over_translators(
    c: &'static Context,
    tr_method: &dyn Fn(&'static Translator) -> R<()>,
    tg_method: &dyn Fn(&'static TranslatorGroup) -> R<()>,
    dir: Direction,
) -> R<()> {
    let tg = c.implementation();
    if let Some(tg) = tg.filter(|_| dir == DOWN) {
        tg_method(tg)?;
        for tr in tg.translators() {
            tr_method(tr)?;
        }
    }
    for child in c.children() {
        recurse_over_translators(child, tr_method, tg_method, dir)?;
    }
    if let Some(tg) = tg.filter(|_| dir == UP) {
        for tr in tg.translators() {
            tr_method(tr)?;
        }
        tg_method(tg)?;
    }
    Ok(())
}

pub(crate) fn init() {
    prim!("ly:translator-group?", 1, 0, false, |a| Ok(Value::bool(as_translator_group(a[0]).is_some())));
}
