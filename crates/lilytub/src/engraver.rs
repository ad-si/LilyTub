//! The base of engravers and their translator groups (lily/engraver.cc,
//! lily/engraver-group.cc, lily/score-engraver.cc,
//! lily/engraver-scheme.cc, lily/translator-dispatch-list.cc,
//! lily/include/grob-info.hh).
//!
//! An engraver is a `TranslatorImpl` whose `is_engraver` returns true and
//! `is_midi` false.  It creates grobs with [`make_item`], [`make_spanner`]
//! and friends, which announce them, and hears about the grobs of other
//! engravers through the acknowledgers it declares with
//! `engraver_acknowledgers!`.

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilytub_scheme::{R, Value, apply, intern, prim, sym};

use crate::context::{Context, find_global_context, find_top_context};
use crate::context_property::GrobPropertyInfo;
use crate::geometry::{DOWN, Direction, START, STOP, UP};
use crate::grob::{Grob, Item, PaperColumn, Spanner, System};
use crate::listener::Listener;
use crate::paper_score::PaperScore;
use crate::prob::{Prob, as_music, as_stream_event};
use crate::scm::{assert_type, to_bool, type_error};
use crate::translator::{Translator, TranslatorMethod, as_translator};
use crate::translator_group::{
    TranslatorGroup, TranslatorGroupImpl, as_translator_group, precomputed_recurse_over_translators, recurse_over_translators,
    register_translator_group,
};
use crate::type_check::print_scm_val;
use crate::{callback, warn};

/// A grob together with the engraver that created it.
#[derive(Clone, Copy)]
pub struct GrobInfo {
    origin_engraver: &'static Translator,
    grob: &'static Grob,
}

impl GrobInfo {
    pub fn new(origin_engraver: &'static Translator, grob: &'static Grob) -> GrobInfo {
        GrobInfo { origin_engraver, grob }
    }

    pub fn grob(&self) -> &'static Grob {
        self.grob
    }

    /// The grob as an item, if it is one (`Grob_info_t<Item>`).
    pub fn item(&self) -> Option<Item> {
        self.grob.as_item()
    }

    /// The grob as a spanner, if it is one (`Grob_info_t<Spanner>`).
    pub fn spanner(&self) -> Option<Spanner> {
        self.grob.as_spanner()
    }

    /// The grob of an acknowledger declared with `Grob_info_t<Item>`:
    /// upstream's trampoline asserts the class of the grob.
    pub fn item_arg(&self) -> R<Item> {
        match self.grob.as_item() {
            Some(item) => Ok(item),
            None => type_error("trampoline", 2, self.grob.self_scm(), "Item"),
        }
    }

    /// The grob of an acknowledger declared with `Grob_info_t<Spanner>`.
    pub fn spanner_arg(&self) -> R<Spanner> {
        match self.grob.as_spanner() {
            Some(spanner) => Ok(spanner),
            None => type_error("trampoline", 2, self.grob.self_scm(), "Spanner"),
        }
    }

    pub fn origin_engraver(&self) -> &'static Translator {
        self.origin_engraver
    }

    pub fn event_cause(&self) -> R<Option<&'static Prob>> {
        self.grob.event_cause()
    }

    pub fn ultimate_event_cause(&self) -> R<Option<&'static Prob>> {
        self.grob.ultimate_event_cause()
    }
}

/// The object upstream uses without checking for a null pointer (and
/// crashes without): `function` is the upstream function, `what` describes
/// the missing object.
pub fn non_null<T>(object: Option<T>, function: &str, what: &str) -> R<T> {
    match object {
        Some(object) => Ok(object),
        None => lilytub_scheme::error::misc(
            function,
            "~a: GNU LilyPond dereferences a null pointer for ~a",
            &[Value::str(function), Value::str(what)],
        ),
    }
}

/// The grob in a context property (`unsmob<Grob> (get_property (this,
/// "currentCommandColumn"))`), for uses where upstream dereferences the
/// result without a check.
pub fn property_grob(tr: &Translator, sym: Value) -> R<&'static Grob> {
    match Grob::unsmob(tr.get_property(sym)) {
        Some(g) => Ok(g),
        None => lilytub_scheme::error::misc(
            tr.class_name(),
            "context property ~a holds no grob: GNU LilyPond dereferences a null pointer",
            &[sym],
        ),
    }
}

/// `LY_ASSERT_SMOB (Engraver, v, pos)`.
pub fn engraver_arg(subr: &str, pos: usize, v: Value) -> R<&'static Translator> {
    match as_translator(v).filter(|t| t.implementation().is_engraver()) {
        Some(t) => Ok(t),
        None => type_error(subr, pos, v, "Engraver"),
    }
}

/// The engraver group of a context, if its translator group is one.
fn group_of_context(ctx: &'static Context) -> Option<(&'static TranslatorGroup, &'static EngraverGroup)> {
    let tg = ctx.implementation()?;
    Some((tg, tg.downcast::<EngraverGroup>()?))
}

/// The engraver group the translator belongs to (`Engraver::get_group`).
pub fn engraver_group(tr: &Translator) -> Option<(&'static TranslatorGroup, &'static EngraverGroup)> {
    group_of_context(tr.context())
}

fn announce_in_own_group(tr: &Translator, info: GrobInfo, start_end: Direction, locally_only: bool) -> R<()> {
    match engraver_group(tr) {
        Some((tg, group)) if locally_only => group.add_grob_to_announce_locally_only(tg, info, start_end),
        Some((tg, group)) => group.add_grob_to_announce(tg, info, start_end),
        None => {
            warn::programming_error("engraver outside of an engraver group", "");
            Ok(())
        }
    }
}

/// Announces a grob to the engravers of this context and of the contexts
/// above (`Engraver::announce_grob (Grob_info)`).
pub fn announce_grob_info(tr: &Translator, info: GrobInfo) -> R<()> {
    announce_in_own_group(tr, info, START, false)
}

/// Announces the end of a grob (`Engraver::announce_end_grob (Grob_info)`).
pub fn announce_end_grob_info(tr: &Translator, info: GrobInfo) -> R<()> {
    announce_in_own_group(tr, info, STOP, false)
}

/// Announces a grob, or its end, starting from the given context instead
/// of the engraver's own.
pub fn announce_grob_in_context(info: GrobInfo, start_end: Direction, ctx: Option<&'static Context>) -> R<()> {
    if let Some((tg, group)) = ctx.and_then(group_of_context) {
        return group.add_grob_to_announce(tg, info, start_end);
    }
    warn::programming_error("announcing grob in invalid context", "");
    Ok(())
}

pub fn announce_grob_locally_only(tr: &Translator, info: GrobInfo) -> R<()> {
    announce_in_own_group(tr, info, START, true)
}

pub fn announce_end_grob_locally_only(tr: &Translator, info: GrobInfo) -> R<()> {
    announce_in_own_group(tr, info, STOP, true)
}

/// Records `cause` (typically a stream event or a grob) as the reason for
/// making `e`, unless `e` already has a cause.
pub fn make_grob_info(tr: &'static Translator, e: &'static Grob, cause: Value) -> R<GrobInfo> {
    let mut cause = cause;
    // TODO upstream: remove the Music case when it is no longer needed.
    if let Some(m) = as_music(cause) {
        cause = m.to_event()?.value();
    }
    if e.get_property(sym!("cause"))?.is_nil() && (as_stream_event(cause).is_some() || Grob::unsmob(cause).is_some()) {
        e.set_property(sym!("cause"), cause)?;
    }
    Ok(GrobInfo::new(tr, e))
}

/// `Engraver::announce_grob (Grob *, SCM cause)`.
pub fn announce_grob(tr: &'static Translator, e: &'static Grob, cause: Value) -> R<()> {
    let info = make_grob_info(tr, e, cause)?;
    announce_grob_info(tr, info)
}

/// `Engraver::announce_end_grob (Grob *, SCM cause)`: `cause` is the
/// object that was the reason for ending `e`.
pub fn announce_end_grob(tr: &'static Translator, e: &'static Grob, cause: Value) -> R<()> {
    let info = make_grob_info(tr, e, cause)?;
    announce_end_grob_info(tr, info)
}

/// Which class of grob to create.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GrobType {
    Item,
    Spanner,
    PaperColumn,
    /// Whatever the grob definition says (`ly:engraver-make-grob`).
    Indeterminate,
}

fn new_grob(kind: GrobType, props: Value) -> R<&'static Grob> {
    Ok(match kind {
        GrobType::Item => Item::new(props)?.grob(),
        GrobType::Spanner => Spanner::new(props)?.grob(),
        GrobType::PaperColumn => PaperColumn::new(props)?.grob(),
        GrobType::Indeterminate => unreachable!("the class is chosen before"),
    })
}

/// Creates the grob; `classes` is the `meta.classes` list of its
/// definition (`Engraver::choose_grob_type`).
fn choose_grob_type(kind: GrobType, classes: Value, props: Value) -> R<&'static Grob> {
    if kind == GrobType::Indeterminate {
        // Without a class given, the definition must name exactly one.
        let Some(first) = classes.as_pair() else {
            warn::error(&format!("meta.classes must be non-empty list, found {}", print_scm_val(classes)), "");
        };
        if !first.cdr().is_nil() {
            warn::error("must have only one element in meta.classes to create a grob without specifying the class", "");
        }
        let klass = first.car();
        let kind = if klass == sym!("Item") {
            GrobType::Item
        } else if klass == sym!("Paper_column") {
            GrobType::PaperColumn
        } else if klass == sym!("Spanner") {
            GrobType::Spanner
        } else {
            warn::error(&format!("grob class should be 'Item, 'Spanner or 'Paper_column, found {}", print_scm_val(klass)), "");
        };
        return new_grob(kind, props);
    }
    let grob = new_grob(kind, props)?;
    let class_name = grob.class_name();
    if !classes.iter().any(|c| c == intern(class_name)) {
        warn::programming_error(
            &format!(
                "grob {} created with disallowed class {} (expected any class in the list {})",
                grob.name(),
                class_name,
                print_scm_val(classes)
            ),
            "",
        );
    }
    Ok(grob)
}

fn internal_make_grob(tr: &'static Translator, kind: GrobType, symbol: Value, cause: Value) -> R<&'static Grob> {
    let props = GrobPropertyInfo::new(tr.context(), symbol).updated()?;
    if !props.is_pair() {
        warn::error(&format!("No grob definition found for `{}'.", symbol.symbol_name().unwrap_or("")), "");
    }
    let assq_ref = |alist: Value, key: Value| crate::general::assq(key, alist).and_then(|e| e.as_pair()).map_or(Value::FALSE, |p| p.cdr());
    let meta = assq_ref(props, sym!("meta"));
    let classes = assq_ref(meta, sym!("classes"));
    let grob = choose_grob_type(kind, classes, props)?;
    announce_grob(tr, grob, cause)?;
    Ok(grob)
}

/// `make_item (name, cause)`: creates and announces an item of the grob
/// type `name` as defined in the engraver's context.
pub fn make_item(tr: &'static Translator, name: &str, cause: Value) -> R<Item> {
    make_item_sym(tr, intern(name), cause)
}

pub fn make_item_sym(tr: &'static Translator, name: Value, cause: Value) -> R<Item> {
    Ok(internal_make_grob(tr, GrobType::Item, name, cause)?.as_item().expect("an item was created"))
}

/// `make_spanner (name, cause)`.
pub fn make_spanner(tr: &'static Translator, name: &str, cause: Value) -> R<Spanner> {
    make_spanner_sym(tr, intern(name), cause)
}

pub fn make_spanner_sym(tr: &'static Translator, name: Value, cause: Value) -> R<Spanner> {
    Ok(internal_make_grob(tr, GrobType::Spanner, name, cause)?.as_spanner().expect("a spanner was created"))
}

/// `make_paper_column (name)`.
pub fn make_column(tr: &'static Translator, name: &str) -> R<PaperColumn> {
    Ok(internal_make_grob(tr, GrobType::PaperColumn, intern(name), Value::NIL)?.as_paper_column().expect("a paper column was created"))
}

/// Creates a grob of the class its definition names
/// (`Engraver::internal_make_indeterminate`).
pub fn make_indeterminate(tr: &'static Translator, name: Value, cause: Value) -> R<&'static Grob> {
    internal_make_grob(tr, GrobType::Indeterminate, name, cause)
}

/// `make_sticky (name, host, cause)`: creates a grob of the same class as
/// `host` that sticks to it, e.g. a footnote or a balloon.
pub fn make_sticky(tr: &'static Translator, name: &str, host: &'static Grob, cause: Value) -> R<&'static Grob> {
    make_sticky_sym(tr, intern(name), host, cause)
}

pub fn make_sticky_sym(tr: &'static Translator, name: Value, host: &'static Grob, cause: Value) -> R<&'static Grob> {
    // `Grob::make_sticky_same_type` of the host's class.
    let sticky = if host.as_system().is_some() {
        warn::error("refusing to create a grob sticking to a System grob; systems should not be created from custom engravers.", "");
    } else if host.as_paper_column().is_some() {
        warn::error(
            &format!(
                "refusing to create a grob sticking to Paper_column grob {}; paper columns should not be created from custom engravers.",
                host.name()
            ),
            "",
        );
    } else if host.as_spanner().is_some() {
        // Ending the sticky spanner is delegated to the
        // Spanner_tracking_engraver; the bounds are inherited implicitly.
        make_spanner_sym(tr, name, cause)?.grob()
    } else {
        make_item_sym(tr, name, cause)?.grob()
    };
    if !sticky.internal_has_interface(sym!("sticky-grob-interface")) {
        warn::programming_error(
            &format!("sticky grob {} created with a type that does not have the sticky-grob-interface", sticky.name()),
            "",
        );
    }
    sticky.set_object(sym!("sticky-host"), host.self_scm());
    sticky.set_x_parent(Some(host));
    sticky.set_y_parent(Some(host));
    Ok(sticky)
}

/// `ly_is_grob_cause`.
pub fn is_grob_cause(obj: Value) -> bool {
    Grob::unsmob(obj).is_some() || as_stream_event(obj).is_some() || obj.is_nil()
}

/// Builds the acknowledger table of an engraver class from pairs of a
/// grob interface (as in `ADD_ACKNOWLEDGER`, e.g. `note_head` for
/// `note-head-interface`) and a method
/// `fn(&self, &'static Translator, GrobInfo) -> R<()>`.  The table is
/// built once per class.
///
/// ```ignore
/// fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
///     let table = if start_end == START {
///         engraver_acknowledgers!(StemEngraver, "Stem_engraver"; "rhythmic_head" => acknowledge_rhythmic_head)
///     } else {
///         engraver_acknowledgers!(StemEngraver, "Stem_engraver"; "tuplet_bracket" => acknowledge_end_tuplet_bracket)
///     };
///     crate::engraver::lookup_acknowledger(table, sym)
/// }
/// ```
#[macro_export]
macro_rules! engraver_acknowledgers {
    ($ty:ty, $class:literal; $($interface:literal => $method:ident),* $(,)?) => {{
        thread_local! {
            static TABLE: ::std::cell::Cell<Option<::lilytub_scheme::Value>> = const { ::std::cell::Cell::new(None) };
        }
        TABLE.with(|cache| match cache.get() {
            Some(v) => v,
            None => {
                let table = ::lilytub_scheme::hashtable::make_table();
                $(
                    let callback = ::lilytub_scheme::prims::native(concat!($class, "::", stringify!($method)), |a| {
                        let &[target, grob, source_engraver] = a else {
                            return ::lilytub_scheme::error::misc("trampoline", "expected an engraver, a grob and its engraver", &[]);
                        };
                        let tr = $crate::translator::translator_arg("trampoline", 1, target)?;
                        let Some(g) = $crate::grob::Grob::unsmob(grob) else {
                            return $crate::scm::type_error("trampoline", 2, grob, "Grob");
                        };
                        let origin = $crate::engraver::engraver_arg("trampoline", 3, source_engraver)?;
                        match tr.downcast::<$ty>() {
                            Some(me) => me.$method(tr, $crate::engraver::GrobInfo::new(origin, g))?,
                            None => return $crate::scm::type_error("trampoline", 1, target, $class),
                        }
                        Ok(::lilytub_scheme::Value::UNSPECIFIED)
                    });
                    ::lilytub_scheme::hashtable::table_set(
                        table,
                        $crate::engraver::interface_symbol($interface),
                        callback,
                        ::lilytub_scheme::hashtable::Mode::Eq,
                    );
                )*
                cache.set(Some(table));
                table
            }
        })
    }};
}

/// The interface symbol for the name used in `ADD_ACKNOWLEDGER`, e.g.
/// `note_head` gives `note-head-interface`.
pub fn interface_symbol(name: &str) -> Value {
    intern(&format!("{}-interface", name.replace('_', "-")))
}

/// The acknowledger for an interface in a table made by
/// `engraver_acknowledgers!`; undefined if there is none.
pub fn lookup_acknowledger(table: Value, sym: Value) -> Value {
    lilytub_scheme::hashtable::table_ref(table, sym, lilytub_scheme::hashtable::Mode::Eq).unwrap_or(Value::UNDEFINED)
}

/// State of a `Score_engraver`.
struct ScoreData {
    system: Cell<Option<System>>,
    pscore: Cell<Option<&'static PaperScore>>,
    /// The grobs announced since the last `typeset_all`.
    elems: RefCell<Vec<&'static Grob>>,
}

/// One entry of the dispatch list for a kind of grob: the acknowledger
/// and the engraver to call it on.
type DispatchEntry = (Value, &'static Translator);

/// What a dispatch list is cached for: grob class, grob name and kind of
/// announcement.
type DispatchKey = (&'static str, Value, Direction);

/// `Engraver_group`, and `Score_engraver` when `score` is set.
pub struct EngraverGroup {
    announce_infos: RefCell<Vec<(GrobInfo, Direction)>>,
    /// Dispatch lists by grob class, grob name and announcement kind.
    /// A grob's interfaces depend on its definition and on its class
    /// (e.g. a System adds system-interface and spanner-interface).
    acknowledge_cache: RefCell<Vec<(DispatchKey, Vec<DispatchEntry>)>>,
    score: Option<ScoreData>,
}

fn group_of(target: Value) -> Option<(&'static TranslatorGroup, &'static EngraverGroup)> {
    let tg = as_translator_group(target)?;
    Some((tg, tg.downcast::<EngraverGroup>()?))
}

/// `GET_LISTENER (engraver_group, method)`.
macro_rules! group_listener {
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

impl EngraverGroup {
    fn new_group() -> Box<dyn TranslatorGroupImpl> {
        Box::new(EngraverGroup { announce_infos: RefCell::new(Vec::new()), acknowledge_cache: RefCell::new(Vec::new()), score: None })
    }

    fn new_score() -> Box<dyn TranslatorGroupImpl> {
        Box::new(EngraverGroup {
            announce_infos: RefCell::new(Vec::new()),
            acknowledge_cache: RefCell::new(Vec::new()),
            score: Some(ScoreData { system: Cell::new(None), pscore: Cell::new(None), elems: RefCell::new(Vec::new()) }),
        })
    }

    /// The paper score being built; only a score engraver has one.
    pub fn paper_score(&self) -> Option<&'static PaperScore> {
        self.score.as_ref().and_then(|s| s.pscore.get())
    }

    fn override_(&self, tg: &'static TranslatorGroup, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let context = tg.context().expect("connected translator group");
        let sym = ev.get_property(sym!("symbol"));
        let mut gpi = GrobPropertyInfo::new(context, sym);
        if to_bool(ev.get_property(sym!("once"))) {
            let token = gpi.temporary_override(ev.get_property(sym!("property-path")), ev.get_property(sym!("value")))?;
            if token.is_pair() {
                let pop = lilytub_scheme::module::core_ref("ly:context-matched-pop-property");
                find_global_context(context).add_finalization(Value::list(&[pop, context.value(), sym, token]))?;
            }
        } else {
            gpi.push(ev.get_property(sym!("property-path")), ev.get_property(sym!("value")))?;
        }
        Ok(())
    }

    fn revert(&self, tg: &'static TranslatorGroup, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else { return Ok(()) };
        let context = tg.context().expect("connected translator group");
        let sym = ev.get_property(sym!("symbol"));
        let mut gpi = GrobPropertyInfo::new(context, sym);
        if to_bool(ev.get_property(sym!("once"))) {
            let token = gpi.temporary_revert(ev.get_property(sym!("property-path")))?;
            if token.is_pair() {
                let pop = lilytub_scheme::module::core_ref("ly:context-matched-pop-property");
                find_global_context(context).add_finalization(Value::list(&[pop, context.value(), sym, token]))?;
            }
        } else {
            gpi.pop(ev.get_property(sym!("property-path")))?;
        }
        Ok(())
    }

    pub fn add_grob_to_announce_locally_only(&self, _tg: &'static TranslatorGroup, info: GrobInfo, start_end: Direction) -> R<()> {
        self.announce_infos.borrow_mut().push((info, start_end));
        if let Some(score) = &self.score
            && start_end == START
        {
            score.pscore.get().expect("score engraver without paper score").root_system().typeset_grob(info.grob())?;
            score.elems.borrow_mut().push(info.grob());
        }
        Ok(())
    }

    /// Announces the grob in this group and in the groups of all contexts
    /// above.
    pub fn add_grob_to_announce(&self, tg: &'static TranslatorGroup, info: GrobInfo, start_end: Direction) -> R<()> {
        let mut current = Some((tg, self));
        while let Some((tg, group)) = current {
            group.add_grob_to_announce_locally_only(tg, info, start_end)?;
            current = tg.context().and_then(Context::get_parent).and_then(group_of_context);
        }
        Ok(())
    }

    /// The acknowledgers of this group's engravers for a grob with the
    /// given interfaces (`Engraver_dispatch_list::create`).
    fn create_dispatch_list(tg: &TranslatorGroup, ifaces: Value, start_end: Direction) -> Vec<DispatchEntry> {
        let mut list = Vec::new();
        for eng in tg.translators() {
            if !eng.implementation().is_engraver() {
                continue;
            }
            for iface in ifaces.iter() {
                let ptr = eng.get_acknowledger(iface, start_end);
                if !ptr.is_undefined() {
                    list.push((ptr, eng));
                }
            }
        }
        list
    }

    fn acknowledge_grobs(&self, tg: &'static TranslatorGroup) -> R<()> {
        // The list of announcements can grow during this loop.
        let mut j = 0;
        loop {
            let Some((info, start_end)) = self.announce_infos.borrow().get(j).copied() else { break };
            j += 1;
            let meta = info.grob().get_property(sym!("meta"))?;
            let Some(name) = crate::general::assq(sym!("name"), meta).and_then(|e| e.as_pair()).map(|p| p.cdr()) else { continue };
            let key = (info.grob().class_name(), name, start_end);
            let cached = self.acknowledge_cache.borrow().iter().find(|(k, _)| *k == key).map(|(_, list)| list.clone());
            let dispatch = match cached {
                Some(list) => list,
                None => {
                    let list = EngraverGroup::create_dispatch_list(tg, info.grob().interfaces(), start_end);
                    self.acknowledge_cache.borrow_mut().push((key, list.clone()));
                    list
                }
            };
            // `Engraver_dispatch_list::apply`: the origin does not hear
            // about its own grobs.
            let origin = info.origin_engraver();
            for (callback, engraver) in dispatch {
                if std::ptr::eq(engraver, origin) {
                    continue;
                }
                apply(callback, &[engraver.value(), info.grob().self_scm(), origin.value()])?;
            }
        }
        Ok(())
    }

    /// Whether grobs wait to be acknowledged in this group or below.
    pub fn pending_grobs(&self, tg: &'static TranslatorGroup) -> bool {
        if !self.announce_infos.borrow().is_empty() {
            return true;
        }
        let Some(context) = tg.context() else { return false };
        context.children().into_iter().filter_map(group_of_context).any(|(child_tg, group)| group.pending_grobs(child_tg))
    }

    /// Lets the engravers process and acknowledge the grobs announced in
    /// this time step, until no new ones appear.
    pub fn do_announces(&self, tg: &'static TranslatorGroup) -> R<()> {
        loop {
            // DOCME upstream: why is this inside the loop?
            if let Some(context) = tg.context() {
                for (child_tg, group) in context.children().into_iter().filter_map(group_of_context) {
                    group.do_announces(child_tg)?;
                }
            }
            loop {
                tg.precomputed_translator_foreach(TranslatorMethod::ProcessAcknowledged)?;
                if self.announce_infos.borrow().is_empty() {
                    break;
                }
                self.acknowledge_grobs(tg)?;
                self.announce_infos.borrow_mut().clear();
            }
            if !self.pending_grobs(tg) {
                break;
            }
        }
        Ok(())
    }

    fn score(&self) -> &ScoreData {
        self.score.as_ref().expect("score engraver")
    }

    fn prepare(&self, tg: &'static TranslatorGroup, _sev: Value) -> R<()> {
        let context = tg.context().expect("connected translator group");
        precomputed_recurse_over_translators(context, TranslatorMethod::StartTranslationTimestep, DOWN)
    }

    fn finish(&self, tg: &'static TranslatorGroup, _sev: Value) -> R<()> {
        let context = tg.context().expect("connected translator group");
        recurse_over_translators(context, &|tr| tr.finalize(), &|tg| tg.finalize(), UP)
    }

    fn one_time_step(&self, tg: &'static TranslatorGroup, _sev: Value) -> R<()> {
        let context = tg.context().expect("connected translator group");
        // pre-process-music runs even in skipTypesetting mode: some
        // engravers need the paper columns it creates in
        // stop-translation-timestep.
        precomputed_recurse_over_translators(context, TranslatorMethod::PreProcessMusic, UP)?;
        if !to_bool(context.get_property(sym!("skipTypesetting"))) {
            precomputed_recurse_over_translators(context, TranslatorMethod::ProcessMusic, UP)?;
            self.do_announces(tg)?;
        }
        precomputed_recurse_over_translators(context, TranslatorMethod::StopTranslationTimestep, UP)?;
        self.typeset_all()
    }

    /// Makes the system the vertical parent of the new grobs that have
    /// none.
    fn typeset_all(&self) -> R<()> {
        let score = self.score();
        let elems: Vec<&'static Grob> = std::mem::take(&mut *score.elems.borrow_mut());
        let system = score.system.get().expect("score engraver without system");
        for elem in elems {
            if elem.get_y_parent().is_none() {
                crate::layout::axis_group_interface::add_element(system.grob(), elem)?;
            }
        }
        Ok(())
    }
}

// Each listener is built at one place only: listeners made from different
// expansions of `callback!` would not compare equal, and could not be removed.
fn override_listener(tg: &'static TranslatorGroup) -> Value {
    group_listener!(tg, "Engraver_group::override", override_)
}

fn revert_listener(tg: &'static TranslatorGroup) -> Value {
    group_listener!(tg, "Engraver_group::revert", revert)
}

fn finish_listener(tg: &'static TranslatorGroup) -> Value {
    group_listener!(tg, "Score_engraver::finish", finish)
}

fn one_time_step_listener(tg: &'static TranslatorGroup) -> Value {
    group_listener!(tg, "Score_engraver::one_time_step", one_time_step)
}

fn prepare_listener(tg: &'static TranslatorGroup) -> Value {
    group_listener!(tg, "Score_engraver::prepare", prepare)
}

impl TranslatorGroupImpl for EngraverGroup {
    fn class_name(&self) -> &'static str {
        if self.score.is_some() { "Score_engraver" } else { "Engraver_group" }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn is_engraver_group(&self) -> bool {
        true
    }

    fn connect_to_context(&self, tg: &'static TranslatorGroup, c: &'static Context) -> R<()> {
        tg.base_connect_to_context(c)?;
        c.event_source().add_listener(override_listener(tg), sym!("Override"));
        c.event_source().add_listener(revert_listener(tg), sym!("Revert"));
        if self.score.is_some() {
            let d = find_top_context(c).event_source();
            d.add_listener(one_time_step_listener(tg), sym!("OneTimeStep"));
            d.add_listener(prepare_listener(tg), sym!("Prepare"));
            d.add_listener(finish_listener(tg), sym!("Finish"));
        }
        Ok(())
    }

    fn disconnect_from_context(&self, tg: &'static TranslatorGroup) -> R<()> {
        if let Some(context) = tg.context() {
            if self.score.is_some() {
                let d = find_top_context(context).event_source();
                d.remove_listener(one_time_step_listener(tg), sym!("OneTimeStep"));
                d.remove_listener(prepare_listener(tg), sym!("Prepare"));
                d.remove_listener(finish_listener(tg), sym!("Finish"));
            }
            context.event_source().remove_listener(override_listener(tg), sym!("Override"));
            context.event_source().remove_listener(revert_listener(tg), sym!("Revert"));
        }
        tg.base_disconnect_from_context()
    }

    fn initialize(&self, tg: &'static TranslatorGroup) -> R<()> {
        if let Some(score) = &self.score {
            let context = tg.context().expect("connected translator group");
            let pscore = PaperScore::new(context.get_output_def());
            score.pscore.set(Some(pscore));
            context.set_property(sym!("output"), pscore.value())?;

            let props = GrobPropertyInfo::new(context, sym!("System")).updated()?;
            pscore.typeset_system(System::new(props)?);
            let system = pscore.root_system();
            score.system.set(Some(system));
            context.set_property(sym!("rootSystem"), system.grob().self_scm())?;
        }
        Ok(())
    }

    fn finalize(&self, _tg: &'static TranslatorGroup) -> R<()> {
        if self.score.is_some() {
            self.typeset_all()?;
        }
        Ok(())
    }
}

fn symbol_arg(subr: &str, pos: usize, v: Value) -> R<Value> {
    assert_type(v.is_symbol(), subr, pos, v, "symbol")?;
    Ok(v)
}

fn cause_arg(subr: &str, pos: usize, v: Value) -> R<Value> {
    assert_type(is_grob_cause(v), subr, pos, v, "grob cause")?;
    Ok(v)
}

pub(crate) fn init() {
    register_translator_group("Engraver_group", EngraverGroup::new_group);
    register_translator_group("Score_engraver", EngraverGroup::new_score);

    prim!("ly:engraver-make-grob", 3, 0, false, |a| {
        let en = engraver_arg("ly_engraver_make_grob", 1, a[0])?;
        let name = symbol_arg("ly_engraver_make_grob", 2, a[1])?;
        let cause = cause_arg("ly_engraver_make_grob", 3, a[2])?;
        Ok(make_indeterminate(en, name, cause)?.self_scm())
    });
    prim!("ly:engraver-make-item", 3, 0, false, |a| {
        let en = engraver_arg("ly_engraver_make_item", 1, a[0])?;
        let name = symbol_arg("ly_engraver_make_item", 2, a[1])?;
        let cause = cause_arg("ly_engraver_make_item", 3, a[2])?;
        Ok(make_item_sym(en, name, cause)?.grob().self_scm())
    });
    prim!("ly:engraver-make-spanner", 3, 0, false, |a| {
        let en = engraver_arg("ly_engraver_make_spanner", 1, a[0])?;
        let name = symbol_arg("ly_engraver_make_spanner", 2, a[1])?;
        let cause = cause_arg("ly_engraver_make_spanner", 3, a[2])?;
        Ok(make_spanner_sym(en, name, cause)?.grob().self_scm())
    });
    prim!("ly:engraver-make-sticky", 4, 0, false, |a| {
        let en = engraver_arg("ly_engraver_make_sticky", 1, a[0])?;
        let name = symbol_arg("ly_engraver_make_sticky", 2, a[1])?;
        let Some(host) = Grob::unsmob(a[2]) else { return type_error("ly_engraver_make_sticky", 3, a[2], "Grob") };
        let cause = cause_arg("ly_engraver_make_sticky", 4, a[3])?;
        Ok(make_sticky_sym(en, name, host, cause)?.self_scm())
    });
    prim!("ly:engraver-announce-end-grob", 3, 0, false, |a| {
        let en = engraver_arg("ly_engraver_announce_end_grob", 1, a[0])?;
        let Some(g) = Grob::unsmob(a[1]) else { return type_error("ly_engraver_announce_end_grob", 2, a[1], "Grob") };
        let cause = cause_arg("ly_engraver_announce_end_grob", 3, a[2])?;
        if en.context().get_parent().is_none() {
            warn::programming_error("context for engraver has been detached", "");
        } else {
            announce_end_grob(en, g, cause)?;
        }
        Ok(Value::UNSPECIFIED)
    });
    // The callback is only called in upstream's checking builds.
    prim!("ly:set-grob-creation-callback", 1, 0, false, |a| {
        crate::grob::check_debug_callback(a[0]);
        Ok(Value::UNSPECIFIED)
    });
}
