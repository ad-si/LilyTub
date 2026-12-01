//! lily/rest-collision-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::make_item;
use crate::grob::{Grob, Item, PaperColumn};
use crate::layout::{note_column, rest_collision};
use crate::moment::Moment;
use crate::translator::{Translator, TranslatorImpl, add_translator};

pub struct RestCollisionEngraver {
    rest_collision: Cell<Option<&'static Grob>>,
}

impl RestCollisionEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(RestCollisionEngraver { rest_collision: Cell::new(None) }))
    }
}

impl TranslatorImpl for RestCollisionEngraver {
    fn class_name(&self) -> &'static str {
        "Rest_collision_engraver"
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

    fn process_acknowledged(&self, tr: &'static Translator) -> R<()> {
        let mut rest_count: usize = 0;
        // Upstream collects the columns in a std::unordered_set of
        // pointers, which libc++ iterates in the reverse of the order of
        // insertion unless a node joins a bucket further down, which
        // depends on the hashes of the addresses (see `get_support_set` in
        // side_position_interface.rs).  The order matters: Rest_collision
        // keeps it among rests of the same direction and shift, and stacks
        // them outwards in that order.  Here the columns come in the reverse of the
        // order of busyGrobs: always libc++'s for two columns, and its most
        // likely one for more.
        let mut columns: Vec<Item> = Vec::new();
        let now = tr.now_mom();

        let mut s = tr.get_property(sym!("busyGrobs"));
        while let Some(p) = s.as_pair() {
            s = p.cdr();
            let g = Grob::unsmob(p.car().cdr()?);
            let m = p.car().car()?.downcast::<Moment>();
            let (Some(g), Some(m)) = (g, m) else { continue };

            if g.internal_has_interface(sym!("rhythmic-head-interface")) && *m > now {
                let Some(column) = g.get_x_parent().and_then(Grob::as_item) else { continue };

                // Only include rests that start now. Include notes that
                // started any time.
                let paper_column = column.get_column();
                let include = !g.internal_has_interface(sym!("rest-interface"))
                    || match paper_column {
                        None => true,
                        Some(paper_column) => PaperColumn::when_mom(paper_column.grob())? == now,
                    };
                if include {
                    if !columns.iter().any(|c| std::ptr::eq(c.grob(), column.grob())) {
                        columns.push(column);
                    }
                    rest_count += usize::from(note_column::has_rests(column.grob())?);
                }
            }
        }

        if self.rest_collision.get().is_none() && rest_count != 0 && columns.len() > 1 {
            let rest_collision = make_item(tr, "RestCollision", Value::NIL)?.grob();
            self.rest_collision.set(Some(rest_collision));
            for column in columns.into_iter().rev() {
                rest_collision::add_column(rest_collision, column.grob())?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.rest_collision.set(None);
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Rest_collision_engraver", Value::NIL, RestCollisionEngraver::create);
}
