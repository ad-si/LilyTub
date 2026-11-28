//! Iterator of `\lyricsto`: advances the lyrics in step with the notes of
//! a melody context (lily/lyric-combine-music-iterator.cc).
//!
//! This iterator is hairy.  It tracks both lyric and melody contexts, and
//! has a complicated communication route, reading and writing properties
//! in both.

use std::any::Any;
use std::cell::Cell;

use lilypot_scheme::{R, Value, sym};

use super::max_moment;
use crate::callback;
use crate::context::{Context, as_context, find_context_below, find_context_near, find_top_context, melisma_busy};
use crate::iterator_constructor;
use crate::listener::Listener;
use crate::moment::Moment;
use crate::music_iterator::{IteratorImpl, MusicIterator, as_iterator};
use crate::prob::{as_music, as_stream_event};
use crate::rational::Rational;
use crate::scm::to_bool;

pub struct LyricCombineMusicIterator {
    music_found: Cell<bool>,
    lyrics_found: Cell<bool>,
    lyrics_context: Cell<Option<&'static Context>>,
    music_context: Cell<Option<&'static Context>>,
    lyricsto_voice_name: Cell<Value>,
    lyricsto_voice_type: Cell<Value>,
    busy_moment: Cell<Moment>,
    pending_grace_moment: Cell<Moment>,
    lyric_iter: Cell<Option<&'static MusicIterator>>,
}

impl Default for LyricCombineMusicIterator {
    fn default() -> LyricCombineMusicIterator {
        LyricCombineMusicIterator {
            music_found: Cell::new(false),
            lyrics_found: Cell::new(false),
            lyrics_context: Cell::new(None),
            music_context: Cell::new(None),
            lyricsto_voice_name: Cell::new(Value::NIL),
            lyricsto_voice_type: Cell::new(Value::NIL),
            busy_moment: Cell::new(Moment::from_main(-Rational::INFINITY)),
            pending_grace_moment: Cell::new(Moment::from_main(Rational::INFINITY)),
            lyric_iter: Cell::new(None),
        }
    }
}

/// The iterator a listener was made for, with its implementation.
fn target_iterator(target: Value) -> Option<(&'static MusicIterator, &'static LyricCombineMusicIterator)> {
    let it = as_iterator(target)?;
    Some((it, it.downcast::<LyricCombineMusicIterator>()?))
}

fn forward_event_listener(it: &'static MusicIterator) -> Value {
    let callback = callback!("Lyric_combine_music_iterator::forward_event", |target, ev| match target_iterator(target) {
        Some((_, me)) => me.forward_event(ev),
        None => Ok(()),
    });
    Listener::make(callback, it.value())
}

fn set_busy_listener(it: &'static MusicIterator) -> Value {
    let callback = callback!("Lyric_combine_music_iterator::set_busy", |target, _ev| {
        if let Some((_, me)) = target_iterator(target) {
            me.set_busy();
        }
        Ok(())
    });
    Listener::make(callback, it.value())
}

fn check_new_context_listener(it: &'static MusicIterator) -> Value {
    let callback = callback!("Lyric_combine_music_iterator::check_new_context", |target, _ev| match target_iterator(target) {
        Some((it, me)) => me.check_new_context(it),
        None => Ok(()),
    });
    Listener::make(callback, it.value())
}

impl LyricCombineMusicIterator {
    /// Forwards an event to the lyrics context.
    fn forward_event(&self, se: Value) -> R<()> {
        if let Some(lyrics) = self.lyrics_context.get()
            && let Some(e) = as_stream_event(se)
        {
            lyrics.event_source().broadcast(e)?;
        }
        Ok(())
    }

    /// It's dubious whether this can ever fully work: due to
    /// associatedVoice switching, this may be triggered for the wrong
    /// music context.
    fn set_busy(&self) {
        if let Some(music) = self.music_context.get() {
            self.busy_moment.set(max_moment(music.now_mom(), self.busy_moment.get()));
        }
    }

    fn set_music_context(&self, it: &'static MusicIterator, to: Option<&'static Context>) {
        let melodic_event_sym = sym!("melodic-event");
        let struct_event_sym = sym!("structural-event");

        if let Some(music) = self.music_context.get() {
            let d = music.events_below();
            d.remove_listener(forward_event_listener(it), struct_event_sym);
            d.remove_listener(set_busy_listener(it), melodic_event_sym);
        }

        self.music_context.set(to);

        if let Some(music) = self.music_context.get() {
            let d = music.events_below();
            d.add_listener(set_busy_listener(it), melodic_event_sym);
            // Forward structural events from the music context to the
            // lyrics context.  The iterators for \repeat and \alternative
            // refrain from announcing their events when they are inside
            // LyricCombineMusic because the way this iterator advances time
            // for the lyrics iterator tends to place them at the wrong
            // point in time.
            d.add_listener(forward_event_listener(it), struct_event_sym);
        }
    }

    fn start_new_syllable(&self) -> bool {
        let Some(lyrics) = self.lyrics_context.get() else { return false };
        let Some(music) = self.music_context.get() else { return false };

        if self.busy_moment.get() < music.now_mom() {
            return false;
        }

        if !to_bool(lyrics.get_property(sym!("ignoreMelismata"))) && melisma_busy(music) {
            return false;
        }

        true
    }

    fn check_new_context(&self, it: &'static MusicIterator) -> R<()> {
        if !it.ok() {
            return Ok(());
        }

        // Search for a possible candidate voice to attach the lyrics to.
        // If none is found, we'll try again next time.
        if let Some(voice) = self.find_voice(it)? {
            self.set_music_context(it, Some(voice));
        }
        Ok(())
    }

    /// Looks for a suitable voice to align lyrics to.
    ///
    /// Returns `None` if nothing should change; i.e., if we already listen
    /// to the right voice, or if we don't yet listen to a voice but no
    /// appropriate voice could be found.
    fn find_voice(&self, it: &'static MusicIterator) -> R<Option<&'static Context>> {
        let mut voice_name = self.lyricsto_voice_name.get();
        let running = match self.lyrics_context.get() {
            Some(lyrics) => lyrics.get_property(sym!("associatedVoice")),
            None => Value::NIL,
        };
        let mut voice_type = self.lyricsto_voice_type.get();
        if running.is_string()
            && let Some(lyrics) = self.lyrics_context.get()
        {
            voice_name = running;
            voice_type = lyrics.get_property(sym!("associatedVoiceType"));
        }

        if let Some(name) = voice_name.as_string()
            && self.music_context.get().is_none_or(|music| name != music.id_string())
            && voice_type.is_symbol()
        {
            let top = it.get_context().map(find_top_context);
            return find_context_below(top, voice_type, &name);
        }

        Ok(None)
    }
}

impl IteratorImpl for LyricCombineMusicIterator {
    fn class_name(&self) -> &'static str {
        // Upstream does not override the class name.
        "Music_iterator"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn run_always(&self, _it: &'static MusicIterator) -> bool {
        self.lyric_iter.get().is_some_and(MusicIterator::ok) && !self.music_context.get().is_some_and(Context::is_removable)
    }
    fn substitute_context(&self, it: &'static MusicIterator, from: &'static Context, to: &'static Context) {
        if !std::ptr::eq(from, to) {
            if it.get_own_context().is_some_and(|c| std::ptr::eq(c, from)) {
                it.set_own_context(Some(to));
            }
            if self.lyrics_context.get().is_some_and(|c| std::ptr::eq(c, from)) {
                self.lyrics_context.set(Some(to));
            }
            if self.music_context.get().is_some_and(|c| std::ptr::eq(c, from)) {
                self.set_music_context(it, Some(to));
            }
        }
    }
    fn preorder_walk(&self, it: &'static MusicIterator, visit: &mut dyn FnMut(&'static MusicIterator)) {
        visit(it);
        if let Some(lyric_iter) = self.lyric_iter.get() {
            lyric_iter.preorder_walk(visit);
        }
    }
    fn create_children(&self, it: &'static MusicIterator) -> R<()> {
        if let Some(m) = as_music(it.get_music().get_property(sym!("element"))) {
            self.lyric_iter.set(Some(it.create_child(m)?));
        }
        Ok(())
    }
    fn create_contexts(&self, it: &'static MusicIterator) -> R<()> {
        let Some(lyric_iter) = self.lyric_iter.get() else { return Ok(()) };
        let context = it.get_context().expect("iterator without context");
        lyric_iter.init_context(context)?;
        self.lyrics_context.set(find_context_below(lyric_iter.get_context(), sym!("Lyrics"), "")?);

        if self.lyrics_context.get().is_none()
            && let Some(m) = as_music(it.get_music().get_property(sym!("element")))
        {
            m.warning("argument of \\lyricsto should contain Lyrics context");
        }

        self.lyricsto_voice_name.set(it.get_music().get_property(sym!("associated-context")));
        self.lyricsto_voice_type.set(it.get_music().get_property(sym!("associated-context-type")));
        if !self.lyricsto_voice_type.get().is_symbol() {
            self.lyricsto_voice_type.set(sym!("Voice"));
        }

        if let Some(voice) = self.find_voice(it)? {
            self.set_music_context(it, Some(voice));
        }

        // Wait for a CreateContext event.  If this isn't done, lyrics can
        // be delayed when voices are created implicitly.  Upstream never
        // removes this listener.
        let g = find_top_context(it.get_context().expect("iterator without context"));
        g.events_below().add_listener(check_new_context_listener(it), sym!("CreateContext"));

        // We do not create a Lyrics context, because the user might create
        // one with a different name, and then we will not find that one.
        Ok(())
    }
    fn process(&self, it: &'static MusicIterator, _when: Moment) -> R<()> {
        // See if associatedVoice has been changed.
        if let Some(new_voice) = self.find_voice(it)? {
            self.set_music_context(it, Some(new_voice));
        }

        self.lyrics_found.set(true);
        let Some(music) = self.music_context.get() else { return Ok(()) };

        if music.get_parent().is_none() {
            // The melody has died.  We die too.
            if let Some(lyrics) = self.lyrics_context.get() {
                lyrics.unset_property(sym!("associatedVoiceContext"))?;
            }
            // Upstream drops the lyrics iterator without quitting it.
            self.lyric_iter.set(None);
            self.set_music_context(it, None);
        }

        if let Some(music) = self.music_context.get()
            && (self.start_new_syllable() || self.busy_moment.get() >= self.pending_grace_moment.get())
            && let Some(lyric_iter) = self.lyric_iter.get()
            && lyric_iter.ok()
        {
            let now = music.now_mom();
            let lyrics = self.lyrics_context.get();
            let include_grace_notes = lyrics.is_some_and(|l| to_bool(l.get_property(sym!("includeGraceNotes"))));
            if !now.grace_part.is_zero() && !include_grace_notes {
                self.pending_grace_moment.set(Moment::from_main(now.main_part));
                return Ok(());
            }
            let mut pending = self.pending_grace_moment.get();
            pending.main_part = Rational::INFINITY;
            self.pending_grace_moment.set(pending);

            let m = lyric_iter.pending_moment();
            if let Some(lyrics) = lyrics {
                lyrics.set_property(sym!("associatedVoiceContext"), music.value())?;
            }
            lyric_iter.process(m)?;

            self.music_found.set(true);
        }

        if let Some(new_voice) = self.find_voice(it)? {
            self.set_music_context(it, Some(new_voice));
        }
        Ok(())
    }
    fn do_quit(&self, it: &'static MusicIterator) -> R<()> {
        // Don't print a warning for empty lyrics (in which case we don't
        // try to find the proper voice, so it will not be found).
        if self.lyrics_found.get() && !self.music_found.get() {
            let m = it.get_music();

            // The defaults are repeated elsewhere.
            let mut voice_type = m.get_property(sym!("associated-context-type"));
            if !voice_type.is_symbol() {
                voice_type = sym!("Voice");
            }

            let id = m.get_property(sym!("associated-context")).as_string().unwrap_or_default();
            m.origin().warning(&format!("cannot find context: {}", Context::diagnostic_id(voice_type, &id)));
        }

        match self.lyric_iter.get() {
            Some(lyric_iter) => lyric_iter.quit(),
            None => Ok(()),
        }
    }
}

/// The voice a lyrics context is attached to: the one this iterator
/// recorded in `associatedVoiceContext`, else one found by name.
///
/// Upstream defines this next to its users, the lyric and extender
/// engravers (lily/lyric-engraver.cc); the iterator itself does not call
/// it.
pub fn get_voice_to_lyrics(lyrics: &'static Context) -> R<Option<&'static Context>> {
    let search_for_voice = to_bool(lyrics.get_property(sym!("searchForVoice")));

    if let Some(c) = as_context(lyrics.get_property(sym!("associatedVoiceContext")))
        && !c.is_removable()
    {
        return Ok(Some(c));
    }

    let voice_name = lyrics.get_property(sym!("associatedVoice"));
    let mut nm = lyrics.id_string();

    if let Some(name) = voice_name.as_string() {
        nm = name;
    } else if nm.is_empty() || !search_for_voice {
        return Ok(None);
    } else if let Some(idx) = nm.rfind('-') {
        nm.truncate(idx);
    }

    let voice_type = lyrics.get_property(sym!("associatedVoiceType"));
    if !voice_type.is_symbol() {
        return Ok(None);
    }

    if let Some(voice) = find_context_near(Some(lyrics), voice_type, &nm)? {
        return Ok(Some(voice));
    }

    find_context_near(Some(lyrics), voice_type, "")
}

pub(crate) fn init() {
    iterator_constructor!("ly:lyric-combine-music-iterator::constructor", LyricCombineMusicIterator);
}
