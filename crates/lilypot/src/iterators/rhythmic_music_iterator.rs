//! Iterator for rhythmic music events that are not enclosed by an
//! `EventChord` (lily/rhythmic-music-iterator.cc).

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::iterator_constructor;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, SimpleMusicIterator};
use crate::prob::as_stream_event;

#[derive(Default)]
pub struct RhythmicMusicIterator {
    base: SimpleMusicIterator,
}

impl IteratorImpl for RhythmicMusicIterator {
    fn class_name(&self) -> &'static str {
        "Rhythmic_music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn base(&self) -> Option<&dyn IteratorImpl> {
        Some(&self.base)
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        self.base.create_contexts(it)?;
        it.descend_to_bottom_context()
    }
    fn process(&self, it: &'static MusicIterator, m: Moment) -> R<()> {
        if !self.base.has_started(it) {
            it.descend_to_bottom_context()?;

            let c = it.get_context().expect("iterator without context");
            let ev = it.get_music().to_event()?;
            let arts = ev.get_property(sym!("articulations"));

            if arts.is_pair() {
                // There is no point in broadcasting articulations like
                // harmonic events that nobody listens to.  Those work
                // exclusively as articulations.
                let mut listened = Vec::new();
                let mut unlistened = Vec::new();
                for art in arts.iter() {
                    let class = as_stream_event(art).map_or(Value::NIL, |a| a.get_property(sym!("class")));
                    if c.event_source().is_listened_class(class) {
                        listened.push(art);
                    } else {
                        unlistened.push(art);
                    }
                }
                ev.set_property(sym!("articulations"), Value::list(&unlistened));
                c.event_source().broadcast(ev)?;
                for art in listened {
                    if let Some(art) = as_stream_event(art) {
                        c.event_source().broadcast(art)?;
                    }
                }
            } else {
                c.event_source().broadcast(ev)?;
            }
        }
        self.base.process(it, m)
    }
}

pub(crate) fn init() {
    iterator_constructor!("ly:rhythmic-music-iterator::constructor", RhythmicMusicIterator);
}
