//! Scales and tonal pitches (lily/scale.cc, lily/pitch.cc).

use std::cmp::Ordering;
use std::fmt;

use lilytub_scheme::value::Vector;
use lilytub_scheme::{Object, R, Value, prim};

use crate::rational::Rational;
use crate::scm::{assert_smob, assert_type, from_rational, is_integer, is_rational, to_i32, to_rational, type_error};
use crate::{lily, smob_predicate};

/// The tones of each scale step above the first one.
pub struct Scale {
    step_tones: Vec<Rational>,
}

impl Scale {
    pub fn new(step_tones: Vec<Rational>) -> Scale {
        Scale { step_tones }
    }

    pub fn step_count(&self) -> i32 {
        self.step_tones.len() as i32
    }

    pub fn normalize_step(&self, step: i32) -> i32 {
        step.rem_euclid(self.step_count())
    }

    pub fn tones_at_step(&self, step: i32, octave: i32) -> Rational {
        let normalized = self.normalize_step(step);
        let octave = octave + (step - normalized) / self.step_count();
        // There are 6 tones in an octave.
        self.step_tones[normalized as usize] + Rational::from(octave * 6)
    }

    pub fn step_size(&self, step: i32) -> Rational {
        let normalized = self.normalize_step(step);
        // Wrap around for the final note of the scale.
        if normalized + 1 == self.step_count() {
            return Rational::from(6) - self.step_tones[normalized as usize];
        }
        self.step_tones[normalized as usize + 1] - self.step_tones[normalized as usize]
    }
}

impl Object for Scale {
    fn type_name(&self) -> &'static str {
        "Scale"
    }
}

/// The scale new pitches refer to: the `default-global-scale` session
/// variable of the `(lily)` module.
fn default_scale() -> &'static Scale {
    thread_local! {
        static FALLBACK: &'static Scale = Box::leak(Box::new(Scale::new(vec![
            Rational::from(0),
            Rational::from(1),
            Rational::from(2),
            Rational::new(5, 2),
            Rational::new(7, 2),
            Rational::new(9, 2),
            Rational::new(11, 2),
        ])));
    }
    match lily!("default-global-scale").downcast::<Scale>() {
        Some(scale) => scale,
        // Before lily.scm has defined it, use the major scale it defines.
        None => FALLBACK.with(|s| *s),
    }
}

/// A pitch in diatonic western music, ordered lexicographically by
/// (octave, note name, alteration).
#[derive(Clone, Copy)]
pub struct Pitch {
    octave: i32,
    notename: i32,
    alteration: Rational,
    scale: &'static Scale,
}

pub const NATURAL_ALTERATION: Rational = Rational::ZERO;

impl Pitch {
    pub fn new(octave: i32, notename: i32, alteration: Rational) -> Pitch {
        let mut p = Pitch { octave, notename, alteration, scale: default_scale() };
        p.normalize_octave();
        p
    }

    pub fn octave(&self) -> i32 {
        self.octave
    }

    pub fn notename(&self) -> i32 {
        self.notename
    }

    pub fn alteration(&self) -> Rational {
        self.alteration
    }

    pub fn compare(&self, other: &Pitch) -> Ordering {
        self.octave.cmp(&other.octave).then(self.notename.cmp(&other.notename)).then_with(|| self.alteration.compare(other.alteration))
    }

    pub fn steps(&self) -> i32 {
        self.notename + self.octave * self.scale.step_count()
    }

    pub fn tone_pitch(&self) -> Rational {
        self.scale.tones_at_step(self.notename, self.octave) + self.alteration
    }

    /// Pitch height in 12th-octave steps.  Does not assume a normalised
    /// pitch, as it is used during normalisation.
    pub fn rounded_semitone_pitch(&self) -> i32 {
        (self.tone_pitch() * Rational::from(2) + Rational::new(1, 2)).to_f64().floor() as i32
    }

    pub fn rounded_quartertone_pitch(&self) -> i32 {
        (self.tone_pitch() * Rational::from(4) + Rational::new(1, 2)).to_f64().floor() as i32
    }

    fn normalize_octave(&mut self) {
        let count = self.scale.step_count();
        let normalized = self.notename.rem_euclid(count);
        self.octave += (self.notename - normalized) / count;
        self.notename = normalized;
    }

    fn normalize_alteration(&mut self) {
        while self.alteration > Rational::from(1) {
            self.alteration -= self.scale.step_size(self.notename);
            self.notename += 1;
        }
        while self.alteration < Rational::from(-1) {
            self.notename -= 1;
            self.alteration += self.scale.step_size(self.notename);
        }
    }

    pub fn normalized(&self) -> Pitch {
        let mut p = *self;
        p.normalize_alteration();
        p.normalize_octave();
        p
    }

    pub fn transposed(&self, delta: Pitch) -> Pitch {
        let mut p = *self;
        let new_alter = p.tone_pitch() + delta.tone_pitch();
        p.octave += delta.octave;
        p.notename += delta.notename;
        p.alteration += new_alter - p.tone_pitch();
        p.normalize_octave();
        p
    }

    pub fn negated(&self) -> Pitch {
        pitch_interval(self, &Pitch::default())
    }

    fn up_to(&mut self, notename: i32) {
        if self.notename > notename {
            self.octave += 1;
        }
        self.notename = notename;
    }

    fn down_to(&mut self, notename: i32) {
        if self.notename < notename {
            self.octave -= 1;
        }
        self.notename = notename;
    }

    /// Interprets this pitch relative to `p`: the result is the pitch with
    /// this note name nearest to `p`, shifted by this pitch's octave marks.
    pub fn to_relative_octave(&self, p: Pitch) -> Pitch {
        // Account for c' being octave 1 rather than 0.
        let oct_mod = self.octave + 1;
        let mut up = p;
        let mut down = p;
        up.alteration = self.alteration;
        down.alteration = self.alteration;
        up.up_to(self.notename);
        down.down_to(self.notename);
        let h = p.steps();
        let mut n = if (up.steps() - h).abs() < (down.steps() - h).abs() { up } else { down };
        n.octave += oct_mod;
        n
    }

    /// Wraps a copy as a Scheme object (`smobbed_copy`).
    pub fn to_value(self) -> Value {
        Value::foreign(self)
    }
}

impl Default for Pitch {
    fn default() -> Pitch {
        Pitch { octave: 0, notename: 0, alteration: Rational::ZERO, scale: default_scale() }
    }
}

impl PartialEq for Pitch {
    fn eq(&self, other: &Pitch) -> bool {
        self.notename == other.notename && self.octave == other.octave && self.alteration == other.alteration
    }
}

impl PartialOrd for Pitch {
    fn partial_cmp(&self, other: &Pitch) -> Option<Ordering> {
        Some(self.compare(other))
    }
}

/// The interval that transposes `from` to `to`.
pub fn pitch_interval(from: &Pitch, to: &Pitch) -> Pitch {
    let sound = to.tone_pitch() - from.tone_pitch();
    let pt = Pitch::new(to.octave - from.octave, to.notename - from.notename, to.alteration - from.alteration);
    pt.transposed(Pitch::new(0, 0, sound - pt.tone_pitch()))
}

const ACCIDENTAL_NAMES: [&str; 9] = ["eses", "eseh", "es", "eh", "", "ih", "is", "isih", "isis"];

impl fmt::Display for Pitch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = (self.notename + 2) % self.scale.step_count();
        write!(f, "{}", (b'a' + n as u8) as char)?;
        let quarter_tones = (self.alteration * Rational::from(4)).to_f64();
        let index = (quarter_tones + 4.0).round_ties_even();
        if index >= 0.0 && (index as usize) < ACCIDENTAL_NAMES.len() {
            write!(f, "{}", ACCIDENTAL_NAMES[index as usize])?;
        } else {
            write!(f, "??")?;
        }
        if self.octave >= 0 {
            for _ in 0..=self.octave {
                write!(f, "'")?;
            }
        } else {
            for _ in 0..(-self.octave - 1) {
                write!(f, ",")?;
            }
        }
        Ok(())
    }
}

impl Object for Pitch {
    fn type_name(&self) -> &'static str {
        "Pitch"
    }
    fn print(&self, out: &mut String, _write: bool) {
        out.push_str(&format!("#<Pitch {self} >"));
    }
    fn equal(&self, other: Value) -> bool {
        other.downcast::<Pitch>().is_some_and(|p| p == self)
    }
}

fn pitch_arg(subr: &str, pos: usize, v: Value) -> R<Pitch> {
    assert_smob::<Pitch>(subr, pos, v, "Pitch").copied()
}

pub(crate) fn init() {
    smob_predicate!("ly:note-scale?", Scale);
    prim!("ly:make-scale", 1, 0, false, |a| {
        let tones: Option<Vec<Rational>> = a[0]
            .get::<Vector>()
            .and_then(|steps| steps.iter().map(|step| if is_rational(step) { Some(to_rational(step)) } else { None }).collect());
        match tones {
            Some(tones) => Ok(Value::foreign(Scale::new(tones))),
            None => type_error("ly_make_scale", 1, a[0], "vector of rational"),
        }
    });

    smob_predicate!("ly:pitch?", Pitch);
    prim!("ly:make-pitch", 2, 1, false, |a| {
        const SUBR: &str = "ly_make_pitch";
        assert_type(is_integer(a[0]), SUBR, 1, a[0], "integer")?;
        assert_type(is_integer(a[1]), SUBR, 2, a[1], "integer")?;
        let alter = a.get(2).copied().filter(|v| !v.is_undefined()).unwrap_or(Value::fixnum(0));
        assert_type(is_rational(alter), SUBR, 3, alter, "rational")?;
        Ok(Pitch::new(to_i32(a[0]), to_i32(a[1]), to_rational(alter)).to_value())
    });
    prim!("ly:pitch-transpose", 2, 0, false, |a| {
        let p = pitch_arg("ly_pitch_transpose", 1, a[0])?;
        let delta = pitch_arg("ly_pitch_transpose", 2, a[1])?;
        Ok(p.transposed(delta).to_value())
    });
    prim!("ly:pitch-negate", 1, 0, false, |a| Ok(pitch_arg("ly_pitch_negate", 1, a[0])?.negated().to_value()));
    prim!("ly:pitch-steps", 1, 0, false, |a| Ok(Value::int(pitch_arg("ly_pitch_steps", 1, a[0])?.steps() as i64)));
    prim!("ly:pitch-octave", 1, 0, false, |a| Ok(Value::int(pitch_arg("ly_pitch_octave", 1, a[0])?.octave() as i64)));
    prim!("ly:pitch-alteration", 1, 0, false, |a| Ok(from_rational(pitch_arg("ly_pitch_alteration", 1, a[0])?.alteration())));
    prim!("ly:pitch-notename", 1, 0, false, |a| Ok(Value::int(pitch_arg("ly_pitch_notename", 1, a[0])?.notename() as i64)));
    prim!("ly:pitch-tones", 1, 0, false, |a| Ok(from_rational(pitch_arg("ly_pitch_tones", 1, a[0])?.tone_pitch())));
    prim!("ly:pitch-quartertones", 1, 0, false, |a| {
        Ok(Value::int(pitch_arg("ly_pitch_quartertones", 1, a[0])?.rounded_quartertone_pitch() as i64))
    });
    prim!("ly:pitch-semitones", 1, 0, false, |a| {
        Ok(Value::int(pitch_arg("ly_pitch_semitones", 1, a[0])?.rounded_semitone_pitch() as i64))
    });
    prim!("ly:pitch<?", 2, 0, false, |a| {
        let p = pitch_arg("ly_pitch_less_p", 1, a[0])?;
        let q = pitch_arg("ly_pitch_less_p", 2, a[1])?;
        Ok(Value::bool(p.compare(&q) == Ordering::Less))
    });
    prim!("ly:pitch-diff", 2, 0, false, |a| {
        let p = pitch_arg("ly_pitch_diff", 1, a[0])?;
        let root = pitch_arg("ly_pitch_diff", 2, a[1])?;
        Ok(pitch_interval(&root, &p).to_value())
    });
}
