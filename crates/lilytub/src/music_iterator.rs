//! Music iterators walk a music expression in time order, creating
//! contexts and reporting events to them (lily/music-iterator.cc), with
//! the iterators used when a music type names none:
//! `Simple_music_iterator`, `Event_iterator` and `Music_wrapper_iterator`.
//!
//! Upstream has a C++ class per kind of iterator, derived from
//! `Music_iterator`, sometimes through intermediate classes.  Here
//! `MusicIterator` is the Scheme-visible object and the kind is an
//! `IteratorImpl` it owns.  A derived kind embeds the implementation of
//! its upstream base class and returns it from `base`; trait methods it
//! does not override then fall through to the base, like virtual
//! functions.  All methods receive the `MusicIterator` they belong to.

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{Object, R, Value, apply, prim, sym};

use crate::context::Context;
use crate::input::Input;
use crate::moment::Moment;
use crate::prob::{Prob, as_music};
use crate::warn;

pub trait IteratorImpl: 'static {
    /// The upstream class name, e.g. `Sequential_iterator`.
    fn class_name(&self) -> &'static str;
    fn as_any(&self) -> &dyn Any;

    /// The embedded implementation of the upstream base class, if the
    /// base is not `Music_iterator` itself.
    fn base(&self) -> Option<&dyn IteratorImpl> {
        None
    }

    fn get_context(&self, it: &'static MusicIterator) -> Option<&'static Context> {
        match self.base() {
            Some(b) => b.get_context(it),
            None => it.get_own_context(),
        }
    }
    fn set_context(&self, it: &'static MusicIterator, c: Option<&'static Context>) {
        match self.base() {
            Some(b) => b.set_context(it, c),
            None => it.set_own_context(c),
        }
    }
    fn substitute_context(&self, it: &'static MusicIterator, from: &'static Context, to: &'static Context) {
        match self.base() {
            Some(b) => b.substitute_context(it, from, to),
            None => {
                if !std::ptr::eq(from, to) && it.get_own_context().is_some_and(|c| std::ptr::eq(c, from)) {
                    it.set_own_context(Some(to));
                }
            }
        }
    }
    /// The next moment at which the iterator has something to do;
    /// infinity when it is done.
    fn pending_moment(&self, it: &'static MusicIterator) -> Moment {
        match self.base() {
            Some(b) => b.pending_moment(it),
            None => Moment::INFINITY,
        }
    }
    /// Whether the iterator wants to be processed at every moment even
    /// when it has no pending moment of its own.
    fn run_always(&self, it: &'static MusicIterator) -> bool {
        match self.base() {
            Some(b) => b.run_always(it),
            None => false,
        }
    }
    fn process(&self, it: &'static MusicIterator, until: Moment) -> R<()> {
        match self.base() {
            Some(b) => b.process(it, until),
            None => Ok(()),
        }
    }
    /// Visits this iterator, then its children.
    fn preorder_walk(&self, it: &'static MusicIterator, visit: &mut dyn FnMut(&'static MusicIterator)) {
        match self.base() {
            Some(b) => b.preorder_walk(it, visit),
            None => visit(it),
        }
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        match self.base() {
            Some(b) => b.create_children(it),
            None => Ok(()),
        }
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        match self.base() {
            Some(b) => b.create_contexts(it),
            None => Ok(()),
        }
    }
    fn do_quit(&self, it: &'static MusicIterator) -> R<()> {
        match self.base() {
            Some(b) => b.do_quit(it),
            None => Ok(()),
        }
    }
    /// A virtual function of `Sequential_iterator` rather than of
    /// `Music_iterator`: called after the sequence has moved on to its
    /// next element, to let subclasses do certain things.
    fn next_element(&self, it: &'static MusicIterator) -> R<()> {
        match self.base() {
            Some(b) => b.next_element(it),
            None => Ok(()),
        }
    }
}

pub struct MusicIterator {
    me: Cell<Value>,
    parent: Cell<Option<&'static MusicIterator>>,
    /// The context this iterator reports to.  Setting it counts as a
    /// reference that keeps the context alive (upstream's
    /// `Context_handle`).
    handle: Cell<Option<&'static Context>>,
    music: Cell<Option<&'static Prob>>,
    music_length: Cell<Moment>,
    start_mom: Cell<Moment>,
    imp: Box<dyn IteratorImpl>,
}

impl Object for MusicIterator {
    fn type_name(&self) -> &'static str {
        "Music_iterator"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<{}>", self.class_name()));
    }
}

pub fn as_iterator(v: Value) -> Option<&'static MusicIterator> {
    v.downcast::<MusicIterator>()
}

impl MusicIterator {
    pub fn new(imp: Box<dyn IteratorImpl>) -> &'static MusicIterator {
        let v = Value::foreign(MusicIterator {
            me: Cell::new(Value::FALSE),
            parent: Cell::new(None),
            handle: Cell::new(None),
            music: Cell::new(None),
            music_length: Cell::new(Moment::ZERO),
            start_mom: Cell::new(Moment::ZERO),
            imp,
        });
        let it = v.downcast::<MusicIterator>().expect("iterator");
        it.me.set(v);
        it
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    pub fn class_name(&self) -> &'static str {
        self.imp.class_name()
    }

    pub fn implementation(&self) -> &dyn IteratorImpl {
        self.imp.as_ref()
    }

    /// The implementation as a `T`, where `T` is the iterator's own kind
    /// or one of its upstream base classes.
    pub fn downcast<T: IteratorImpl>(&self) -> Option<&T> {
        let mut imp: &dyn IteratorImpl = self.imp.as_ref();
        loop {
            if let Some(t) = imp.as_any().downcast_ref::<T>() {
                return Some(t);
            }
            imp = imp.base()?;
        }
    }

    pub fn music_get_length(&self) -> Moment {
        self.music_length.get()
    }

    pub fn music_start_mom(&self) -> Moment {
        self.start_mom.get()
    }

    pub fn get_music(&self) -> &'static Prob {
        self.music.get().expect("iterator without music")
    }

    pub fn origin(&self) -> Option<Input> {
        self.music.get().map(Prob::origin)
    }

    pub fn warning(&self, s: &str) {
        match self.origin() {
            Some(origin) => origin.warning(s),
            None => warn::warning(s, ""),
        }
    }

    pub fn programming_error(&self, s: &str) {
        match self.origin() {
            Some(origin) => origin.programming_error(s),
            None => warn::programming_error(s, ""),
        }
    }

    pub fn get_parent(&self) -> Option<&'static MusicIterator> {
        self.parent.get()
    }

    pub fn get_own_context(&self) -> Option<&'static Context> {
        self.handle.get()
    }

    pub fn set_own_context(&self, c: Option<&'static Context>) {
        let old = self.handle.get();
        let same = match (old, c) {
            (Some(a), Some(b)) => std::ptr::eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some(old) = old {
                old.remove_client();
            }
            self.handle.set(c);
            if let Some(new) = c {
                new.add_client();
            }
        }
    }

    pub fn get_context(&'static self) -> Option<&'static Context> {
        self.imp.get_context(self)
    }

    pub fn set_context(&'static self, c: Option<&'static Context>) {
        self.imp.set_context(self, c);
    }

    pub fn substitute_context(&'static self, from: &'static Context, to: &'static Context) {
        self.imp.substitute_context(self, from, to);
    }

    pub fn pending_moment(&'static self) -> Moment {
        self.imp.pending_moment(self)
    }

    pub fn run_always(&'static self) -> bool {
        self.imp.run_always(self)
    }

    pub fn ok(&'static self) -> bool {
        self.pending_moment() < Moment::INFINITY || self.run_always()
    }

    pub fn process(&'static self, until: Moment) -> R<()> {
        self.imp.process(self, until)
    }

    pub fn preorder_walk(&'static self, visit: &mut dyn FnMut(&'static MusicIterator)) {
        self.imp.preorder_walk(self, visit);
    }

    /// Creates the iterator for `m`: with the constructor the music type
    /// names in `iterator-ctor`, else an event or simple iterator.
    fn create_iterator(parent: Option<&'static MusicIterator>, m: &'static Prob) -> R<&'static MusicIterator> {
        let ctor = m.get_property(sym!("iterator-ctor"));
        let p = if ctor.is_procedure() {
            let iter = apply(ctor, &[])?;
            match as_iterator(iter) {
                Some(p) => p,
                None => return crate::scm::type_error("create_iterator", 0, iter, "Music_iterator"),
            }
        } else if m.is_mus_type("event") {
            // Upstream first tries a cast of the music to `Music_wrapper`,
            // which is not a music class and so never applies.
            MusicIterator::new(Box::new(EventIterator::default()))
        } else {
            MusicIterator::new(Box::new(SimpleMusicIterator::default()))
        };
        p.parent.set(parent);
        p.music.set(Some(m));
        p.music_length.set(m.get_length()?);
        p.start_mom.set(m.start_mom()?);
        p.imp.create_children(p)?;
        Ok(p)
    }

    pub fn create_top_iterator(music: &'static Prob) -> R<&'static MusicIterator> {
        MusicIterator::create_iterator(None, music)
    }

    pub fn create_child(&'static self, music: &'static Prob) -> R<&'static MusicIterator> {
        MusicIterator::create_iterator(Some(self), music)
    }

    /// Gives the iterator its context and lets it create the contexts of
    /// its children.
    pub fn init_context(&'static self, report: &'static Context) -> R<()> {
        if self.get_own_context().is_none() {
            self.set_own_context(Some(report));
            self.imp.create_contexts(self)
        } else {
            self.programming_error("context already initialized; skipping");
            Ok(())
        }
    }

    /// Descends to a bottom context, implicitly creating one if necessary.
    pub fn descend_to_bottom_context(&'static self) -> R<()> {
        let c = self.get_context().expect("iterator without context");
        if !c.is_bottom_context() {
            self.set_context(Some(c.get_default_interpreter("")?));
        }
        Ok(())
    }

    /// Concretely: if the current context is Global, descends to Score.
    pub fn descend_to_user_accessible_context(&'static self) -> R<()> {
        let c = self.get_context().expect("iterator without context");
        if !c.is_accessible_to_user() {
            match c.get_user_accessible_interpreter()? {
                Some(c) => self.set_context(Some(c)),
                None => self.programming_error("cannot find an accessible context"),
            }
        }
        Ok(())
    }

    /// Sends the event `m` to the bottom context.
    pub fn report_event(&'static self, m: &'static Prob) -> R<()> {
        self.descend_to_bottom_context()?;
        if !m.is_mus_type("event") {
            m.programming_error("Sending non-event to context");
        }
        let c = self.get_context().expect("iterator without context");
        let ev = m.to_event()?;
        c.event_source().broadcast(ev)
    }

    pub fn quit(&'static self) -> R<()> {
        let result = self.imp.do_quit(self);
        self.set_own_context(None);
        result
    }

    /// Moves to the context of a child iterator if that is deeper down in
    /// the hierarchy.
    pub fn descend_to_child(&'static self, child_report: Option<&'static Context>) {
        let me_report = self.get_context();
        if is_child_context(me_report, child_report) {
            self.set_context(child_report);
        }
    }

    /// The nearest iterator at or above this one whose music is of the
    /// given type.
    pub fn find_above_by_music_type(&'static self, type_sym: Value) -> Option<&'static MusicIterator> {
        let mut scope = Some(self);
        while let Some(s) = scope {
            if s.music.get().is_some_and(|m| m.is_music_type(type_sym)) {
                return Some(s);
            }
            scope = s.parent.get();
        }
        None
    }

    /// The nearest iterator at or above this one whose music has a
    /// non-`()` value for the property, with that value.
    pub fn where_defined(&'static self, sym: Value) -> Option<(&'static MusicIterator, Value)> {
        let mut scope = Some(self);
        while let Some(s) = scope {
            if let Some(m) = s.music.get() {
                let val = m.get_property(sym);
                if !val.is_nil() {
                    return Some((s, val));
                }
            }
            scope = s.parent.get();
        }
        None
    }

    /// The value of a music property of this iterator's music or of an
    /// enclosing iterator's music; `()` if none has it.
    pub fn get_property(&'static self, sym: Value) -> Value {
        self.where_defined(sym).map_or(Value::NIL, |(_, v)| v)
    }

    /// The nearest iterator at or above this one whose music carries the
    /// tag; this iterator if there is none or `tag_sym` is not a symbol.
    pub fn where_tagged(&'static self, tag_sym: Value) -> &'static MusicIterator {
        if tag_sym.is_symbol() {
            let mut candidate = Some(self);
            while let Some(c) = candidate {
                match c.where_defined(sym!("tags")) {
                    Some((found, tags)) => {
                        if tags.iter().any(|t| lilytub_scheme::equal(t, tag_sym)) {
                            return found;
                        }
                        candidate = found.get_parent();
                    }
                    None => break,
                }
            }
        }
        self
    }
}

/// Whether `child` is `me` or below it.
pub fn is_child_context(me: Option<&'static Context>, mut child: Option<&'static Context>) -> bool {
    let same = |a: Option<&'static Context>, b: Option<&'static Context>| match (a, b) {
        (Some(x), Some(y)) => std::ptr::eq(x, y),
        (None, None) => true,
        _ => false,
    };
    while child.is_some() && !same(child, me) {
        child = child.and_then(Context::get_parent);
    }
    same(child, me)
}

/// The base class used directly (`ly:music-iterator::constructor`).
#[derive(Default)]
pub struct PlainIterator;

impl IteratorImpl for PlainIterator {
    fn class_name(&self) -> &'static str {
        "Music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Iterator for music that needs nothing but its start and end moment.
#[derive(Default)]
pub struct SimpleMusicIterator {
    pending_moment: Cell<Moment>,
}

impl SimpleMusicIterator {
    pub fn has_started(&self, it: &MusicIterator) -> bool {
        self.pending_moment.get() > it.music_start_mom()
    }
}

impl IteratorImpl for SimpleMusicIterator {
    fn class_name(&self) -> &'static str {
        "Simple_music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        self.pending_moment.set(it.music_start_mom());
        Ok(())
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        let length = it.music_get_length();
        self.pending_moment.set(if m < length { length } else { Moment::INFINITY });
        Ok(())
    }
    fn pending_moment(&self, _it: &'static MusicIterator) -> Moment {
        self.pending_moment.get()
    }
}

/// Iterator reporting a single event at its start.
#[derive(Default)]
pub struct EventIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for EventIterator {
    fn class_name(&self) -> &'static str {
        "Event_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        it.descend_to_bottom_context()?;
        self.base.create_contexts(it)
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if !self.base.has_started(it) {
            it.report_event(it.get_music())?;
        }
        self.base.process(it, m)
    }
}

/// Iterator for music wrapping one `element`.
#[derive(Default)]
pub struct MusicWrapperIterator {
    child_iter: Cell<Option<&'static MusicIterator>>,
}

impl MusicWrapperIterator {
    pub fn get_child(&self) -> Option<&'static MusicIterator> {
        self.child_iter.get()
    }
}

impl IteratorImpl for MusicWrapperIterator {
    fn class_name(&self) -> &'static str {
        "Music_wrapper_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn do_quit(&self, _it: &'static MusicIterator) -> R<()> {
        match self.child_iter.get() {
            Some(child) => child.quit(),
            None => Ok(()),
        }
    }
    fn preorder_walk(&self, it: &'static MusicIterator, visit: &mut dyn FnMut(&'static MusicIterator)) {
        visit(it);
        if let Some(child) = self.child_iter.get() {
            child.preorder_walk(visit);
        }
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        if let Some(m) = as_music(it.get_music().get_property(sym!("element"))) {
            self.child_iter.set(Some(it.create_child(m)?));
        }
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        match (self.child_iter.get(), it.get_own_context()) {
            (Some(child), Some(c)) => child.init_context(c),
            _ => Ok(()),
        }
    }
    fn process(&self, _it: &'static MusicIterator, m: Moment) -> R<()> {
        match self.child_iter.get() {
            Some(child) => child.process(m),
            None => Ok(()),
        }
    }
    fn pending_moment(&self, _it: &'static MusicIterator) -> Moment {
        match self.child_iter.get() {
            Some(child) => child.pending_moment(),
            None => Moment::INFINITY,
        }
    }
    fn get_context(&self, _it: &'static MusicIterator) -> Option<&'static Context> {
        // Without a child there is no fallback to the wrapper's own
        // context: the code creating the hierarchy knows whether the
        // wrapped iterator exists and can ask for the own context.
        self.child_iter.get().and_then(MusicIterator::get_context)
    }
    fn set_context(&self, it: &'static MusicIterator, c: Option<&'static Context>) {
        if let Some(child) = self.child_iter.get() {
            child.set_context(c);
        }
        // The wrapper's own context is kept in sync with the child's.
        it.set_own_context(c);
    }
    fn run_always(&self, _it: &'static MusicIterator) -> bool {
        self.child_iter.get().is_some_and(MusicIterator::run_always)
    }
}

/// Registers the constructor procedure of an iterator class, e.g.
/// `ly:event-iterator::constructor` (`IMPLEMENT_CTOR_CALLBACK`).
#[macro_export]
macro_rules! iterator_constructor {
    ($name:literal, $ty:ty) => {
        ::lilytub_scheme::prim!($name, 0, 0, false, |_| {
            Ok($crate::music_iterator::MusicIterator::new(Box::new(<$ty>::default())).value())
        })
    };
}

pub(crate) fn init() {
    prim!("ly:iterator?", 1, 0, false, |a| Ok(Value::bool(as_iterator(a[0]).is_some())));
    iterator_constructor!("ly:music-iterator::constructor", PlainIterator);
    iterator_constructor!("ly:simple-music-iterator::constructor", SimpleMusicIterator);
    iterator_constructor!("ly:event-iterator::constructor", EventIterator);
    iterator_constructor!("ly:music-wrapper-iterator::constructor", MusicWrapperIterator);
}
