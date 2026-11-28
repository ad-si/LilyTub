//! Dispatchers distribute stream events to listeners by event class
//! (lily/dispatcher.cc, lily/dispatcher-scheme.cc).

use std::cell::Cell;

use lilypot_scheme::hashtable::{self, Mode};
use lilypot_scheme::{Object, R, Value, apply, error, prim, sym, write_string};

use crate::listener::{Listener, same_listener};
use crate::prob::{Prob, as_stream_event};
use crate::scm::{assert_smob, assert_type, to_i32};
use crate::{callback, smob_predicate, warn};

pub struct Dispatcher {
    me: Cell<Value>,
    /// Hash table: event class -> list of `(priority . callback)`, sorted
    /// by priority.
    listeners: Value,
    /// Alist `(dispatcher . priority)` of the dispatchers we listen to.
    dispatchers: Cell<Value>,
    /// The event classes we have listeners for.
    listen_classes: Cell<Value>,
    priority_count: Cell<i32>,
}

impl Object for Dispatcher {
    fn type_name(&self) -> &'static str {
        "Dispatcher"
    }
    fn print(&self, out: &mut String, _write: bool) {
        let alist = apply(crate::lily!("hash-table->alist"), &[self.listeners]).unwrap_or(Value::NIL);
        out.push_str(&format!("#<Dispatcher {}>", write_string(alist)));
    }
}

pub fn as_dispatcher(v: Value) -> Option<&'static Dispatcher> {
    v.downcast::<Dispatcher>()
}

/// The listener that forwards events to `d` (`GET_LISTENER (d, dispatch)`).
fn dispatch_listener(d: &Dispatcher) -> Value {
    let callback = callback!("Dispatcher::dispatch", |target, ev| match as_dispatcher(target) {
        Some(d) => d.dispatch(ev),
        None => Ok(()),
    });
    Listener::make(callback, d.value())
}

impl Dispatcher {
    pub fn new() -> &'static Dispatcher {
        let v = Value::foreign(Dispatcher {
            me: Cell::new(Value::FALSE),
            listeners: hashtable::make_table(),
            dispatchers: Cell::new(Value::NIL),
            listen_classes: Cell::new(Value::NIL),
            priority_count: Cell::new(0),
        });
        let d = v.downcast::<Dispatcher>().expect("dispatcher");
        d.me.set(v);
        d
    }

    pub fn value(&self) -> Value {
        self.me.get()
    }

    fn listener_list(&self, class: Value) -> Value {
        hashtable::table_ref(self.listeners, class, Mode::Eq).unwrap_or(Value::NIL)
    }

    /// Sends the event to the listeners of each of its classes, in
    /// increasing priority order, and never twice to listeners of equal
    /// priority (which is how two dispatchers connected for several event
    /// classes still forward an event only once).
    pub fn dispatch(&self, sev: Value) -> R<()> {
        let Some(ev) = as_stream_event(sev) else {
            return crate::scm::type_error("dispatch", 1, sev, "Stream_event");
        };
        let class_list = ev.get_property(sym!("class"));
        if !class_list.is_pair() {
            ev.warning("Event class should be a list");
            return Ok(());
        }
        // One listener list per class, kept sorted by the priority of its
        // first element; the head of the first list is the next listener.
        let mut lists: Vec<(i32, Value)> = Vec::new();
        for class in class_list.iter() {
            let list = self.listener_list(class);
            if let Some(first) = list.as_pair() {
                let prio = to_i32(first.car().car()?);
                let at = lists.iter().rposition(|(p, _)| *p <= prio).map_or(0, |i| i + 1);
                lists.insert(at, (prio, list));
            }
        }
        let mut last_priority = -1;
        while let Some(&(prio, list)) = lists.first() {
            if prio != last_priority {
                last_priority = prio;
                let listener = list.car()?.cdr()?;
                apply(listener, &[ev.value()])?;
            }
            // Advance in this list and restore the order.
            lists.remove(0);
            let next = list.cdr()?;
            if let Some(first) = next.as_pair() {
                let prio = to_i32(first.car().car()?);
                let at = lists.iter().position(|(p, _)| prio <= *p).unwrap_or(lists.len());
                lists.insert(at, (prio, next));
            }
        }
        Ok(())
    }

    pub fn is_listened_class(&self, classes: Value) -> bool {
        classes.iter().any(|class| self.listener_list(class).is_pair())
    }

    pub fn listened_types(&self) -> Value {
        let mut result = Value::NIL;
        for (key, val) in hashtable::as_table(self.listeners).expect("hash table").entries() {
            if val.is_pair() {
                result = Value::cons(key, result);
            }
        }
        result
    }

    pub fn broadcast(&self, ev: &Prob) -> R<()> {
        self.dispatch(ev.value())
    }

    /// Adds a listener; every call gets a new, higher priority.
    pub fn add_listener(&self, callback: Value, ev_class: Value) {
        self.priority_count.set(self.priority_count.get() + 1);
        self.internal_add_listener(callback, ev_class, self.priority_count.get());
    }

    fn internal_add_listener(&self, callback: Value, ev_class: Value, priority: i32) {
        let list = self.listener_list(ev_class);
        // The first listener for a class registers us for that class with
        // every dispatcher we listen to, with the priority reserved for
        // that connection.  Reusing the priority for further classes is
        // what prevents duplicate broadcasts between two dispatchers.
        if !list.is_pair() {
            for entry in self.dispatchers.get().iter() {
                let Some(e) = entry.as_pair() else { continue };
                if let Some(d) = as_dispatcher(e.car()) {
                    d.internal_add_listener(dispatch_listener(self), ev_class, to_i32(e.cdr()));
                }
            }
            self.listen_classes.set(Value::cons(ev_class, self.listen_classes.get()));
        }
        // Stable merge by priority: the new entry goes after existing
        // entries of the same priority.
        let entry = Value::cons(Value::int(priority as i64), callback);
        let mut items: Vec<Value> = list.iter().collect();
        let at = items.iter().position(|e| e.as_pair().is_some_and(|p| priority < to_i32(p.car()))).unwrap_or(items.len());
        items.insert(at, entry);
        hashtable::table_set(self.listeners, ev_class, Value::list(&items), Mode::Eq);
    }

    /// Removes one occurrence of `listener`.
    pub fn remove_listener(&self, listener: Value, ev_class: Value) {
        let Some(list) = hashtable::table_ref(self.listeners, ev_class, Mode::Eq) else {
            warn::programming_error("remove_listener called with incorrect class.", "");
            return;
        };
        let mut items: Vec<Value> = list.iter().collect();
        let found = items.iter().position(|e| e.as_pair().is_some_and(|p| same_listener(p.cdr(), listener)));
        match found {
            None => warn::warning("Attempting to remove nonexisting listener.", ""),
            Some(i) => {
                items.remove(i);
                hashtable::table_set(self.listeners, ev_class, Value::list(&items), Mode::Eq);
                if items.is_empty() {
                    // Unregister with all dispatchers.
                    for entry in self.dispatchers.get().iter() {
                        if let Some(d) = entry.as_pair().and_then(|e| as_dispatcher(e.car())) {
                            d.remove_listener(dispatch_listener(self), ev_class);
                        }
                    }
                    let classes: Vec<Value> = self.listen_classes.get().iter().filter(|c| *c != ev_class).collect();
                    self.listen_classes.set(Value::list(&classes));
                }
            }
        }
    }

    /// Makes this dispatcher hear the events of `disp`.
    pub fn register_as_listener(&self, disp: &Dispatcher) {
        // All events from `disp` arrive with one priority, so that an event
        // of several listened classes is still delivered only once.
        disp.priority_count.set(disp.priority_count.get() + 1);
        let priority = disp.priority_count.get();
        if self.dispatchers.get().iter().any(|e| e.as_pair().is_some_and(|p| p.car() == disp.value())) {
            warn::warning("Already listening to dispatcher, ignoring request", "");
            return;
        }
        self.dispatchers.set(Value::cons(Value::cons(disp.value(), Value::int(priority as i64)), self.dispatchers.get()));
        let listener = dispatch_listener(self);
        for class in self.listen_classes.get().iter() {
            disp.internal_add_listener(listener, class, priority);
        }
    }

    pub fn unregister_as_listener(&self, disp: &Dispatcher) {
        let remaining: Vec<Value> =
            self.dispatchers.get().iter().filter(|e| !e.as_pair().is_some_and(|p| p.car() == disp.value())).collect();
        self.dispatchers.set(Value::list(&remaining));
        let listener = dispatch_listener(self);
        for class in self.listen_classes.get().iter() {
            disp.remove_listener(listener, class);
        }
    }
}

pub(crate) fn init() {
    smob_predicate!("ly:dispatcher?", Dispatcher);
    smob_predicate!("ly:listener?", Listener);

    prim!("ly:make-dispatcher", 0, 0, false, |_| Ok(Dispatcher::new().value()));
    prim!("ly:connect-dispatchers", 2, 0, false, |a| {
        let to = assert_smob::<Dispatcher>("ly_connect_dispatchers", 1, a[0], "Dispatcher")?;
        let from = assert_smob::<Dispatcher>("ly_connect_dispatchers", 2, a[1], "Dispatcher")?;
        to.register_as_listener(from);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:disconnect-dispatchers", 2, 0, false, |a| {
        let to = assert_smob::<Dispatcher>("ly_disconnect_dispatchers", 1, a[0], "Dispatcher")?;
        let from = assert_smob::<Dispatcher>("ly_disconnect_dispatchers", 2, a[1], "Dispatcher")?;
        to.unregister_as_listener(from);
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:add-listener", 2, 0, true, |a| {
        assert_type(a[0].is_procedure(), "ly_add_listener", 1, a[0], "procedure")?;
        let d = assert_smob::<Dispatcher>("ly_add_listener", 2, a[1], "Dispatcher")?;
        for (i, &class) in a[2..].iter().enumerate() {
            if !class.is_symbol() {
                return error::wrong_type_expecting("ly_add_listener", 3 + i, "symbol", class);
            }
            d.add_listener(a[0], class);
        }
        Ok(Value::UNSPECIFIED)
    });
    prim!("ly:listened-event-types", 1, 0, false, |a| {
        Ok(assert_smob::<Dispatcher>("ly_listened_event_types", 1, a[0], "Dispatcher")?.listened_types())
    });
    prim!("ly:listened-event-class?", 2, 0, false, |a| {
        let d = assert_smob::<Dispatcher>("ly_listened_event_class_p", 1, a[0], "Dispatcher")?;
        assert_type(a[1].is_pair(), "ly_listened_event_class_p", 2, a[1], "pair")?;
        Ok(Value::bool(d.is_listened_class(a[1])))
    });
    prim!("ly:broadcast", 2, 0, false, |a| {
        let d = assert_smob::<Dispatcher>("ly_broadcast", 1, a[0], "Dispatcher")?;
        let Some(ev) = as_stream_event(a[1]) else {
            return crate::scm::type_error("ly_broadcast", 2, a[1], "Stream_event");
        };
        d.broadcast(ev)?;
        Ok(Value::UNSPECIFIED)
    });
}
