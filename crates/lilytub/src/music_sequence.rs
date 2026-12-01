//! Length, start and relative-pitch callbacks of compound music
//! (lily/music-sequence.cc, music-wrapper.cc, grace-music.cc,
//! lyric-combine-music.cc, relative-octave-music.cc,
//! relative-octave-check.cc, calculated-sequential-music.cc).

use lilytub_scheme::{R, Value, apply, prim, sym};

use crate::duration::Duration;
use crate::moment::Moment;
use crate::pitch::Pitch;
use crate::prob::{Prob, as_music, as_prob, music_arg, music_list_to_relative};
use crate::rational::Rational;
use crate::scm::type_error;
use crate::warn;

pub fn transpose_music_list(list: Value, delta: Pitch) -> R<()> {
    for item in list.iter() {
        if let Some(p) = as_prob(item) {
            p.transpose(delta)?;
        }
    }
    Ok(())
}

pub fn cumulative_length(list: Value) -> R<Moment> {
    let mut length = Moment::ZERO;
    for item in list.iter() {
        match as_music(item) {
            Some(mus) => length += mus.get_length()?,
            None => warn::programming_error("Music sequence should have music elements", ""),
        }
    }
    Ok(length)
}

pub fn maximum_length(list: Value) -> R<Moment> {
    let mut dur = Moment::ZERO;
    let mut definite = false;
    let mut indefinite = false;
    for item in list.iter() {
        match as_music(item) {
            None => {
                warn::programming_error("Music sequence should have music elements", "");
                // Damage control, hopefully.
                definite = true;
            }
            Some(m) => {
                let len = m.get_length()?;
                if len < Moment::INFINITY {
                    definite = true;
                    if dur < len {
                        dur = len;
                    }
                } else {
                    indefinite = true;
                }
            }
        }
    }
    // An empty set has zero length.  In a set with mixed definite- and
    // indefinite-length music, the indefinite-length music is expected to
    // depend on the definite-length music and is ignored.  An indefinite
    // length is only propagated for a non-empty set where the length of
    // every element is indefinite.
    Ok(if definite || !indefinite { dur } else { Moment::INFINITY })
}

pub fn minimum_start(list: Value) -> R<Moment> {
    let mut m = Moment::ZERO;
    for item in list.iter() {
        match as_music(item) {
            Some(mus) => {
                let start = mus.start_mom()?;
                if start < m {
                    m = start;
                }
            }
            None => warn::programming_error("Music sequence should have music elements", ""),
        }
    }
    Ok(m)
}

pub fn first_start(list: Value) -> R<Moment> {
    let mut accum = Moment::ZERO;
    // Accumulate grace time until the first element with non-grace time.
    for item in list.iter() {
        let Some(mus) = as_music(item) else {
            warn::programming_error("Music sequence should have music elements", "");
            break;
        };
        accum.grace_part += mus.start_mom()?.grace_part;
        if !mus.get_length()?.is_zero() {
            break;
        }
    }
    Ok(accum)
}

fn wrapper_length(me: &Prob) -> R<Moment> {
    match as_music(me.get_property(sym!("element"))) {
        Some(elt) => elt.get_length(),
        None => Ok(Moment::ZERO),
    }
}

/// The elements of calculated sequential music, from its
/// `elements-callback`.
pub fn calc_elements(me: &Prob) -> R {
    let proc = me.get_property(sym!("elements-callback"));
    if proc.is_procedure() {
        return apply(proc, &[me.value()]);
    }
    warn::programming_error("calculated sequential music cannot find elements-callback", "");
    Ok(Value::NIL)
}

fn pitch_arg(subr: &str, pos: usize, v: Value) -> R<Pitch> {
    match v.downcast::<Pitch>() {
        Some(p) => Ok(*p),
        None => type_error(subr, pos, v, "Pitch"),
    }
}

pub(crate) fn init() {
    prim!("ly:music-sequence::maximum-length-callback", 1, 0, false, |a| {
        let me = music_arg("maximum_length_callback", 1, a[0])?;
        Ok(maximum_length(me.get_property(sym!("elements")))?.to_value())
    });
    prim!("ly:music-sequence::event-chord-length-callback", 1, 0, false, |a| {
        let me = music_arg("event_chord_length_callback", 1, a[0])?;
        // A preset duration is used in chord repetitions.
        if let Some(d) = me.get_property(sym!("duration")).downcast::<Duration>() {
            return Ok(Moment::from_main(d.length()).to_value());
        }
        Ok(maximum_length(me.get_property(sym!("elements")))?.to_value())
    });
    prim!("ly:music-sequence::cumulative-length-callback", 1, 0, false, |a| {
        let me = music_arg("cumulative_length_callback", 1, a[0])?;
        Ok(cumulative_length(me.get_property(sym!("elements")))?.to_value())
    });
    prim!("ly:music-sequence::minimum-start-callback", 1, 0, false, |a| {
        let me = music_arg("minimum_start_callback", 1, a[0])?;
        Ok(minimum_start(me.get_property(sym!("elements")))?.to_value())
    });
    prim!("ly:music-sequence::first-start-callback", 1, 0, false, |a| {
        let me = music_arg("first_start_callback", 1, a[0])?;
        Ok(first_start(me.get_property(sym!("elements")))?.to_value())
    });
    prim!("ly:music-sequence::simultaneous-relative-callback", 2, 0, false, |a| {
        let me = music_arg("simultaneous_relative_callback", 1, a[0])?;
        let p = pitch_arg("simultaneous_relative_callback", 2, a[1])?;
        Ok(music_list_to_relative(me.get_property(sym!("elements")), p, false)?.to_value())
    });
    prim!("ly:music-sequence::event-chord-relative-callback", 2, 0, false, |a| {
        let me = music_arg("event_chord_relative_callback", 1, a[0])?;
        let p = pitch_arg("event_chord_relative_callback", 2, a[1])?;
        Ok(music_list_to_relative(me.get_property(sym!("elements")), p, true)?.to_value())
    });

    prim!("ly:music-wrapper::start-callback", 1, 0, false, |a| {
        let me = music_arg("start_callback", 1, a[0])?;
        let start = match as_music(me.get_property(sym!("element"))) {
            Some(elt) => elt.start_mom()?,
            None => Moment::ZERO,
        };
        Ok(start.to_value())
    });
    prim!("ly:music-wrapper::length-callback", 1, 0, false, |a| { Ok(wrapper_length(music_arg("length_callback", 1, a[0])?)?.to_value()) });
    prim!("ly:grace-music::start-callback", 1, 0, false, |a| {
        let l = wrapper_length(music_arg("length_callback", 1, a[0])?)?;
        Ok(Moment::new(Rational::ZERO, -(l.main_part + l.grace_part)).to_value())
    });
    prim!("ly:lyric-combine-music::length-callback", 1, 0, false, |a| {
        let me = music_arg("length_callback", 1, a[0])?;
        let first = me.get_property(sym!("elements")).car()?;
        Ok(music_arg("length_callback", 1, first)?.get_length()?.to_value())
    });

    prim!("ly:relative-octave-music::no-relative-callback", 2, 0, false, |a| Ok(a[1]));
    prim!("ly:relative-octave-music::relative-callback", 2, 0, false, |a| Ok(a[1]));
    prim!("ly:relative-octave-check::relative-callback", 2, 0, false, |a| {
        let p = pitch_arg("relative_callback", 2, a[1])?;
        let m = music_arg("relative_callback", 1, a[0])?;
        let mut delta_oct = 0;
        if let Some(check_p) = m.get_property(sym!("pitch")).downcast::<Pitch>() {
            let no_octave = Pitch::new(-1, check_p.notename(), check_p.alteration());
            let result = no_octave.to_relative_octave(p);
            if result != *check_p {
                m.warning(&format!("Failed octave check, got: {result}"));
                delta_oct = check_p.octave() - result.octave();
            }
        }
        Ok(Pitch::new(p.octave() + delta_oct, p.notename(), p.alteration()).to_value())
    });

    prim!("ly:calculated-sequential-music::length", 1, 0, false, |a| {
        let me = music_arg("length", 1, a[0])?;
        Ok(cumulative_length(calc_elements(me)?)?.to_value())
    });
    prim!("ly:calculated-sequential-music::start", 1, 0, false, |a| {
        let me = music_arg("start", 1, a[0])?;
        Ok(first_start(calc_elements(me)?)?.to_value())
    });
}
