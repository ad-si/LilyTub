//! lily/text-spanner-engraver.cc

use std::any::Any;
use std::cell::Cell;

use lilytub_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, announce_end_grob, lookup_acknowledger, make_spanner, property_grob};
use crate::engraver_acknowledgers;
use crate::geometry::{Axis, CENTER, Direction, LEFT, RIGHT, START};
use crate::grob::{Spanner, add_bound_item, pointer_group_interface};
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::span_event_listener::SpanEventListener;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct TextSpannerEngraver {
    text_span_listener: SpanEventListener,
    span: Cell<Option<Spanner>>,
    finished: Cell<Option<Spanner>>,
}

impl TextSpannerEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(TextSpannerEngraver {
            text_span_listener: SpanEventListener::unique(),
            span: Cell::new(None),
            finished: Cell::new(None),
        }))
    }

    fn listen_text_span(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.text_span_listener.listen(ev);
        Ok(())
    }

    fn typeset_all(&self, tr: &'static Translator) -> R<()> {
        if let Some(finished) = self.finished.get() {
            if finished.get_bound(RIGHT)?.is_none() {
                let e = property_grob(tr, sym!("currentMusicalColumn"))?;
                finished.set_bound(RIGHT, e)?;
            }
            self.finished.set(None);
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let column = info.item_arg()?.grob();
        if let Some(span) = self.span.get() {
            pointer_group_interface::add_grob(span.grob(), sym!("note-columns"), column)?;
            if span.get_bound(LEFT)?.is_none() {
                add_bound_item(span, column)?;
            }
        } else if let Some(finished) = self.finished.get() {
            pointer_group_interface::add_grob(finished.grob(), sym!("note-columns"), column)?;
            if finished.get_bound(RIGHT)?.is_none() {
                add_bound_item(finished, column)?;
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(TextSpannerEngraver, "Text_spanner_engraver";
        "text_span" => listen_text_span,
    )
}

impl TranslatorImpl for TextSpannerEngraver {
    fn class_name(&self) -> &'static str {
        "Text_spanner_engraver"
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
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(TextSpannerEngraver, "Text_spanner_engraver";
            "note_column" => acknowledge_note_column,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if let Some(ender) = self.text_span_listener.get_stop() {
            match self.span.get() {
                None => ender.warning("cannot find start of text spanner"),
                Some(span) => {
                    self.finished.set(Some(span));
                    announce_end_grob(tr, span.grob(), Value::NIL)?;
                    self.span.set(None);
                }
            }
        }

        if let Some(starter) = self.text_span_listener.get_start() {
            match self.span.get() {
                Some(span) => {
                    starter.warning("already have a text spanner");
                    span.warning("text spanner was started here");
                }
                None => {
                    let span = make_spanner(tr, "TextSpanner", starter.value())?;
                    self.span.set(Some(span));

                    let d_scm = starter.get_property(sym!("direction"));
                    if Direction::from_value(d_scm) != CENTER {
                        span.set_property(sym!("direction"), d_scm)?;
                    }

                    side_position_interface::set_axis(span.grob(), Axis::Y)?;
                }
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        if let Some(span) = self.span.get()
            && span.get_bound(LEFT)?.is_none()
        {
            let e = property_grob(tr, sym!("currentMusicalColumn"))?;
            span.set_bound(LEFT, e)?;
        }

        self.typeset_all(tr)?;
        self.text_span_listener.reset();
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.typeset_all(tr)?;
        if let Some(span) = self.span.get() {
            span.warning("unterminated text spanner");
            span.suicide();
            self.span.set(None);
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Text_spanner_engraver", listeners(), TextSpannerEngraver::create);
}
