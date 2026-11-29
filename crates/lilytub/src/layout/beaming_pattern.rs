//! lily/beaming-pattern.cc (lily/include/beaming-pattern.hh)
//!
//! Generates the beamlet counts of the stems of a beam from the durations
//! of the notes; `Beam::set_beaming` copies them to the stems.
//!
//! Beam counts are `unsigned` upstream and wrap around like there.

use lilytub_scheme::{R, Value, error, sym};

use crate::context::{Context, measure_length};
use crate::duration::Duration;
use crate::geometry::{CENTER, Direction, Drul, LEFT, RIGHT};
use crate::layout::tuplet_description::{TupletDescription, scm_to_unsigned};
use crate::rational::Rational;
use crate::scm::{is_rational, to_bool, to_rational};
use crate::warn;

/// `Beaming_options`: the context settings that govern beaming.
#[derive(Clone, Copy, Debug)]
pub struct BeamingOptions {
    pub subdivide_beams: bool,
    pub strict_beat_beaming: bool,
    pub respect_incomplete_beams: bool,

    pub beat_structure: Value,
    pub beat_base: Rational,
    /// The length of the beat structure in whole notes.  It normally equals
    /// the measure length, but in music with irregular measures the beat
    /// structure may be longer than the current measure (and be used only
    /// partly) or shorter (and be repeated to fill the measure).
    pub period: Rational,

    pub minimum_subdivision_interval: Rational,
    pub maximum_subdivision_interval: Rational,
}

impl Default for BeamingOptions {
    fn default() -> BeamingOptions {
        BeamingOptions {
            subdivide_beams: false,
            strict_beat_beaming: false,
            respect_incomplete_beams: false,
            beat_structure: Value::NIL,
            beat_base: Rational::new(1, 4),
            period: Rational::from_int(1),
            minimum_subdivision_interval: Rational::ZERO,
            maximum_subdivision_interval: Rational::INFINITY,
        }
    }
}

/// `from_scm<Rational>` without a fallback, as `ly_scm_list_t<Rational>`
/// applies it to its elements.
fn scm_to_rational(v: Value) -> R<Rational> {
    if is_rational(v) {
        Ok(to_rational(v))
    } else {
        error::scm_error(
            sym!("wrong-type-arg"),
            "",
            "Wrong type (expecting ~A): ~S",
            Value::list(&[Value::str("exact integer"), v]),
            Value::list(&[v]),
        )
    }
}

impl BeamingOptions {
    /// `Beaming_options (Context const *)`: the current values in the context.
    pub fn from_context(c: &Context) -> R<BeamingOptions> {
        let rational_or = |v: Value, fallback: Rational| if is_rational(v) { to_rational(v) } else { fallback };
        let subdivide_beams = to_bool(c.get_property(sym!("subdivideBeams")));
        let strict_beat_beaming = to_bool(c.get_property(sym!("strictBeatBeaming")));
        let respect_incomplete_beams = to_bool(c.get_property(sym!("respectIncompleteBeams")));
        let beat_structure = c.get_property(sym!("beatStructure"));
        let beat_base = rational_or(c.get_property(sym!("beatBase")), Rational::new(1, 4));
        let period = BeamingOptions::calc_period(c, beat_structure, beat_base)?;
        Ok(BeamingOptions {
            subdivide_beams,
            strict_beat_beaming,
            respect_incomplete_beams,
            beat_structure,
            beat_base,
            period,
            minimum_subdivision_interval: rational_or(c.get_property(sym!("beamMinimumSubdivision")), Rational::ZERO),
            maximum_subdivision_interval: rational_or(c.get_property(sym!("beamMaximumSubdivision")), Rational::INFINITY),
        })
    }

    fn calc_period(context: &Context, beat_structure: Value, beat_base: Rational) -> R<Rational> {
        let mut total_beats = Rational::ZERO;
        let mut s = beat_structure;
        while let Some(p) = s.as_pair() {
            total_beats += scm_to_rational(p.car())?;
            s = p.cdr();
        }
        let period = beat_base * total_beats;
        // A period of 0 is likely in a senza-misura passage (no beat structure).
        Ok(if !period.is_zero() { period } else { measure_length(context) })
    }
}

/// `intlog2`: fatal for arguments that are not positive, as upstream.
pub(crate) fn intlog2(d: i64) -> i32 {
    if d <= 0 {
        warn::error(&format!("intlog2 with negative argument: {d}"), "");
    }
    crate::duration::intlog2(d)
}

fn rhythmic_importance_for_position(r: Rational) -> i32 {
    intlog2(r.denominator()) - 2 - if r.denominator() == 1 { intlog2(r.numerator()) } else { 0 }
}

fn rhythmic_importance_for_length(r: Rational) -> i32 {
    intlog2(r.denominator()) - 2 - intlog2(r.numerator())
}

/// `%` on integers where the divisor may be zero.  That is undefined in
/// C++; on arm64, where the reference binary runs, the division yields 0
/// and the remainder is the dividend.
fn rem_i64(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { a.wrapping_rem(b) }
}

fn rem_u32(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { a % b }
}

/// `std::max` and `std::min` for `Rational`.
fn rat_max(a: Rational, b: Rational) -> Rational {
    if a < b { b } else { a }
}

fn rat_min(a: Rational, b: Rational) -> Rational {
    if b < a { b } else { a }
}

fn same_tuplet(a: Option<&'static TupletDescription>, b: Option<&'static TupletDescription>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => std::ptr::eq(a, b),
        _ => false,
    }
}

/// A stem belonging to a beam.  Sometimes (for example, if the stem
/// belongs to a rest and stemlets are not used) the stem is invisible.
///
/// The `rhythmic_importance` tells the significance of the moment at which
/// the element occurs; smaller values are more important.  For consecutive
/// 32nd notes it will likely be 0 3 2 3 1 3 2 3 0 3 2 3 ...
#[derive(Clone, Copy)]
struct BeamRhythmicElement {
    start_moment: Rational,
    beam_count: u32,
    /// The beam counts towards the left and the right neighbour.
    beam_count_drul: Drul<u32>,
    rhythmic_importance: i32,
    /// Rests are "invisible".
    invisible: bool,
    duration: Duration,
    /// The innermost tuplet the stem is in.
    tuplet: Option<&'static TupletDescription>,
}

impl BeamRhythmicElement {
    fn new(m: Rational, inv: bool, duration: Duration, tuplet: Option<&'static TupletDescription>) -> BeamRhythmicElement {
        let beam_count = std::cmp::max(duration.duration_log() - 2, 0) as u32;
        BeamRhythmicElement {
            start_moment: m,
            beam_count,
            beam_count_drul: Drul::new(beam_count, beam_count),
            // Upstream leaves this uninitialised until `set_rhythmic_importance`.
            rhythmic_importance: 0,
            invisible: inv,
            duration,
            tuplet,
        }
    }

    fn count(&self) -> u32 {
        self.beam_count
    }
}

/// `Span_position`: the current and the next beat moment of one layer of
/// tuplet spans (or of the root, the beat structure period).  A new tuplet
/// gets its own; when it ends, that of its parent is in effect again.
struct SpanPosition {
    beat_base: Rational,
    beat_length: u32,
    current_moment: Rational,
    next_moment: Rational,
    moment_num: i32,
    end_moment: Rational,
    tuplet: Option<&'static TupletDescription>,
}

impl SpanPosition {
    /// For a tuplet.  Its start may be negative, so `current_moment`
    /// starts with the value of `next_moment`.  For a sextuplet,
    /// `beat_length` is 3.
    fn for_tuplet(tuplet: &'static TupletDescription) -> SpanPosition {
        let den = tuplet.denominator;
        // The lowest set bit of the denominator.
        let lowest_bit = den & den.wrapping_neg();
        SpanPosition {
            beat_base: (tuplet.tuplet_stop() - tuplet.tuplet_start()) / Rational::from_int(i64::from(den)),
            // Division by zero (a denominator of 0) is undefined upstream;
            // on arm64 it yields 0.
            beat_length: den.checked_div(lowest_bit).unwrap_or(0),
            current_moment: tuplet.tuplet_start(),
            next_moment: tuplet.tuplet_start(),
            moment_num: -1,
            end_moment: tuplet.tuplet_stop(),
            tuplet: Some(tuplet),
        }
    }

    /// The root span.
    fn root(beat_base: Rational, beat_length: u32, start: Rational, end: Rational) -> SpanPosition {
        SpanPosition { beat_base, beat_length, current_moment: start, next_moment: start, moment_num: -1, end_moment: end, tuplet: None }
    }

    /// Aligns the moments; must be called before each stem.
    fn update(&mut self, pos: Rational) {
        while self.next_moment <= pos {
            self.current_moment = self.next_moment;
            self.next_moment += self.beat_base;
            self.moment_num = self.moment_num.wrapping_add(1);
        }
    }

    fn beat_level(&self) -> u32 {
        // Incomplete "beats" and the start of a tuplet span do not get
        // their rhythmic importance value lowered.
        if self.moment_num == 0 || rem_u32(self.moment_num as u32, self.beat_length) != 0 {
            return 0;
        }
        let beat_num = self.moment_num.checked_div(self.beat_length as i32).unwrap_or(0);
        (intlog2(i64::from(beat_num & beat_num.wrapping_neg())) + 1) as u32
    }
}

/// `Beaming_pattern`.
pub struct BeamingPattern {
    /// The measure position of the first stem; must not be negative.
    pub measure_offset: Rational,
    infos: Vec<BeamRhythmicElement>,
}

impl BeamingPattern {
    /// For grace beaming, which involves negative stem start moments, the
    /// caller reduces the measure position so that it is not negative.
    pub fn new(measure_offset: Rational) -> BeamingPattern {
        if measure_offset < Rational::ZERO {
            warn::programming_error("measure offset should not be negative", "");
        }
        BeamingPattern { measure_offset, infos: Vec::new() }
    }

    /// Sets the beamlet counts of the stems.
    pub fn beamify(&mut self, options: &BeamingOptions) -> R<()> {
        if self.infos.len() <= 1 {
            return Ok(());
        }

        self.unbeam_invisible_stems();

        self.set_rhythmic_importance(options)?;

        let n = self.infos.len();
        {
            let mut flag_directions = vec![CENTER; n];
            let mut cur_beat = Rational::ZERO;
            let mut next_beat = self.infos[0].start_moment - self.measure_offset;
            let mut remaining_beats = Value::NIL;

            // Stems at the boundaries of tuplet spans keep the direction
            // CENTER; the first and the last stem need not be looked at.
            for i in 1..n - 1 {
                let left_count = self.infos[i - 1].count();
                let right_count = self.infos[i + 1].count();

                if !self.at_span_start(i) && !self.at_span_stop(i) && self.infos[i].count() > std::cmp::min(left_count, right_count) {
                    while next_beat <= self.infos[i].start_moment {
                        if remaining_beats.is_nil() {
                            remaining_beats = options.beat_structure;
                        }

                        cur_beat = next_beat;
                        // Like upstream, fails for an empty beat structure.
                        next_beat += Rational::from_int(i64::from(scm_to_unsigned(remaining_beats.car()?)?)) * options.beat_base;
                        remaining_beats = remaining_beats.cdr()?;
                    }

                    let point_right = if !options.strict_beat_beaming && left_count != right_count {
                        right_count > left_count
                    } else if (self.infos[i].start_moment == cur_beat) != (self.end_moment(i) == next_beat) {
                        self.infos[i].start_moment == cur_beat
                    } else {
                        self.infos[i].rhythmic_importance < self.infos[i + 1].rhythmic_importance
                    };

                    flag_directions[i] = if point_right { RIGHT } else { LEFT };
                }
            }

            // Correct the flag directions for subdivision.
            for i in 1..n - 1 {
                if flag_directions[i] == CENTER && flag_directions[i - 1] == LEFT {
                    flag_directions[i] = RIGHT;
                }
                if flag_directions[i] == CENTER && flag_directions[i + 1] == RIGHT {
                    flag_directions[i] = LEFT;
                }
            }

            for i in 1..n - 1 {
                if flag_directions[i] != CENTER {
                    // The beamlet count in the flag direction is kept, so
                    // the neighbour on the other side is looked at.
                    let opposite_dir = -flag_directions[i];
                    let neighbor_ind = if opposite_dir == LEFT { i - 1 } else { i + 1 };
                    // If the neighbour has more beamlets, it is the one
                    // that chips its beamlet count.
                    if self.infos[i].count() >= self.infos[neighbor_ind].count() {
                        let chip = std::cmp::max(self.infos[i].count() - self.infos[neighbor_ind].count(), 1);
                        let count = &mut self.infos[i].beam_count_drul[opposite_dir];
                        *count = count.wrapping_sub(chip);
                    }
                }
            }
        }

        if options.subdivide_beams
            && options.maximum_subdivision_interval.numerator() != 0
            && options.minimum_subdivision_interval.is_finite()
        {
            self.subdivide_beams(options);
        }

        // Stems at the boundaries of tuplets have no beamlets sticking out
        // of the tuplet range.
        for i in 1..n - 1 {
            if self.at_span_start(i) {
                self.infos[i].beam_count_drul[LEFT] = std::cmp::min(self.beamlet_count(i, LEFT), self.beamlet_count(i - 1, RIGHT));
            } else if self.at_span_stop(i) {
                self.infos[i].beam_count_drul[RIGHT] = std::cmp::min(self.beamlet_count(i, RIGHT), self.beamlet_count(i + 1, LEFT));
            }
        }
        Ok(())
    }

    fn set_rhythmic_importance(&mut self, options: &BeamingOptions) -> R<()> {
        // Index 0 is the front of upstream's forward list: the innermost
        // span.  The list is never empty, since the root span stays.
        let mut span_contexts = vec![SpanPosition::root(
            options.period,
            1,
            self.infos[0].start_moment - self.measure_offset,
            self.end_moment(self.infos.len() - 1),
        )];
        // The factor of the duration does not suffice in certain cases, so
        // the current factor follows the incoming and outgoing tuplet spans.
        let mut current_factor = Rational::from_int(1);

        for i in 0..self.infos.len() {
            let stem_pos = self.infos[i].start_moment;

            // Delete expired tuplet spans.
            while let Some(cur_tuplet) = span_contexts[0].tuplet {
                if cur_tuplet.tuplet_stop() > stem_pos {
                    break;
                }
                // Undo the factor of the expired tuplet span.
                current_factor /= Rational::from_int(i64::from(cur_tuplet.numerator));
                current_factor *= Rational::from_int(i64::from(cur_tuplet.denominator));
                span_contexts.remove(0);
            }

            // Insert the tuplet spans that have not been added yet.
            {
                let mut insert_position = 0;
                let current_parent = span_contexts[0].tuplet;
                let mut tuplet_it = self.infos[i].tuplet;
                while !same_tuplet(tuplet_it, current_parent) {
                    // Upstream dereferences a null pointer if the stem is
                    // not inside the tuplet that is still running.
                    let Some(tuplet) = tuplet_it else {
                        return error::misc("Beaming_pattern::set_rhythmic_importance", "stem outside of the current tuplet span", &[]);
                    };
                    if tuplet.tuplet_start() < stem_pos {
                        span_contexts.insert(insert_position, SpanPosition::for_tuplet(tuplet));
                        insert_position += 1;
                        current_factor *= Rational::from_int(i64::from(tuplet.numerator));
                        current_factor /= Rational::from_int(i64::from(tuplet.denominator));
                    }
                    // The rhythmic importance of the start of a tuplet span
                    // comes from the parent context.  The first stem of the
                    // beam need not be the first note of its tuplet span,
                    // whereas a later stem with a different tuplet span is
                    // the start of that span.
                    else if i > 0 {
                        break;
                    }

                    tuplet_it = tuplet.parent.get();
                }
            }

            let end_i = self.end_moment(i);
            let cur_position = &mut span_contexts[0];
            cur_position.update(stem_pos);

            // If the current stem introduces new tuplets, their factors are
            // not used until the next stem: the stem at the start of a
            // tuplet span stands for the whole tuplet in the parent span.
            let info = &mut self.infos[i];
            if stem_pos == cur_position.current_moment {
                info.rhythmic_importance =
                    rhythmic_importance_for_length((cur_position.next_moment - cur_position.current_moment) / current_factor)
                        - cur_position.beat_level() as i32;
            } else {
                let moment_relative_to_beat = (stem_pos - cur_position.current_moment) / current_factor;

                // The numerator of the maximum subdivision interval may be
                // greater than 1.  Using the beamlet count where the
                // numerator of the relative moment is not divisible by it
                // means: do not subdivide here.
                if options.maximum_subdivision_interval.is_finite()
                    && rem_i64(moment_relative_to_beat.numerator(), options.maximum_subdivision_interval.numerator()) != 0
                {
                    info.rhythmic_importance = info.duration.duration_log() - 2;
                } else {
                    info.rhythmic_importance = rhythmic_importance_for_position(moment_relative_to_beat);

                    // Keeps the subdivision structure of the tuplet
                    // denominator: without it, a sextuplet of 6 equal notes
                    // would subdivide between the 2nd and the 3rd note.
                    info.rhythmic_importance = std::cmp::max(
                        info.rhythmic_importance,
                        rhythmic_importance_for_length((cur_position.next_moment - stem_pos) / current_factor),
                    );

                    // An incomplete right side of the subdivision makes the
                    // value higher.
                    if options.respect_incomplete_beams && end_i < cur_position.end_moment {
                        info.rhythmic_importance = std::cmp::max(
                            info.rhythmic_importance,
                            rhythmic_importance_for_length((cur_position.end_moment - stem_pos) / current_factor),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    fn subdivide_beams(&mut self, options: &BeamingOptions) {
        // Minimum and maximum mean the opposite for beam counts and for
        // intervals: the counts are logarithms of the denominators.
        let check_minimum_subdivision_count = options.maximum_subdivision_interval.is_finite();
        // A minimum subdivision interval of 0 is not looked at.
        let check_maximum_subdivision_count = options.minimum_subdivision_interval.numerator() != 0;
        let mut minimum_subdivision_count = 0;
        let mut maximum_subdivision_count = 0;

        if check_minimum_subdivision_count {
            minimum_subdivision_count = rhythmic_importance_for_position(options.maximum_subdivision_interval);
        }

        if check_maximum_subdivision_count {
            maximum_subdivision_count = rhythmic_importance_for_position(options.minimum_subdivision_interval);

            if check_minimum_subdivision_count {
                maximum_subdivision_count +=
                    intlog2(options.maximum_subdivision_interval.numerator()) - intlog2(options.minimum_subdivision_interval.numerator());
            }
        }

        if !check_minimum_subdivision_count || minimum_subdivision_count < 1 {
            minimum_subdivision_count = 1;
        }
        // Beam counts are set to at least the minimum subdivision count;
        // the maximum is only compared with the rhythmic importance.
        for i in 1..self.infos.len() - 1 {
            let predicted_left_count = std::cmp::max(self.infos[i].rhythmic_importance, minimum_subdivision_count) as u32;
            let predicted_right_count = std::cmp::max(self.infos[i + 1].rhythmic_importance, minimum_subdivision_count) as u32;

            // Only one side can be chipped off.
            if (!check_maximum_subdivision_count || self.infos[i].rhythmic_importance <= maximum_subdivision_count)
                && predicted_left_count < self.beamlet_count(i, LEFT)
                && self.beamlet_count(i, RIGHT) == self.infos[i].count()
            {
                self.infos[i].beam_count_drul[LEFT] = predicted_left_count;
            } else if (!check_maximum_subdivision_count || self.infos[i + 1].rhythmic_importance <= maximum_subdivision_count)
                && predicted_right_count < self.beamlet_count(i, RIGHT)
                && self.beamlet_count(i, LEFT) == self.infos[i].count()
            {
                self.infos[i].beam_count_drul[RIGHT] = predicted_right_count;
            }
        }
    }

    /// Invisible stems are treated as though they had the same number of
    /// beams as their least-beamed neighbour.
    fn unbeam_invisible_stems(&mut self) {
        for i in 1..self.infos.len() {
            if self.infos[i].invisible {
                let b = std::cmp::min(self.infos[i].count(), self.infos[i - 1].count());
                self.infos[i].beam_count = b;
                self.infos[i].beam_count_drul = Drul::new(b, b);
            }
        }

        if !self.infos.is_empty() {
            for i in 0..self.infos.len() - 1 {
                if self.infos[i].invisible {
                    let b = std::cmp::min(self.infos[i].count(), self.infos[i + 1].count());
                    self.infos[i].beam_count = b;
                    self.infos[i].beam_count_drul = Drul::new(b, b);
                }
            }
        }
    }

    pub fn add_stem(&mut self, m: Rational, inv: bool, duration: Duration, tuplet: Option<&'static TupletDescription>) {
        if self.infos.last().is_some_and(|last| m <= last.start_moment) {
            warn::programming_error("stem moment is less than or equal to than previous stem moment", "");
        }
        self.infos.push(BeamRhythmicElement::new(m, inv, duration, tuplet));
    }

    /// Upstream throws `std::out_of_range` (and terminates) for a stem
    /// that is not in the pattern.
    pub fn beamlet_count(&self, i: usize, d: Direction) -> u32 {
        self.infos.get(i).expect("Beaming_pattern::beamlet_count: no such stem").beam_count_drul[d]
    }

    pub fn start_moment(&self, i: usize) -> Rational {
        self.infos[i].start_moment
    }

    pub fn end_moment(&self, i: usize) -> Rational {
        self.infos[i].start_moment + self.infos[i].duration.length()
    }

    fn at_span_start(&self, i: usize) -> bool {
        self.start_moment(i)
            == match self.infos[i].tuplet {
                Some(tuplet) => rat_max(tuplet.tuplet_start(), self.start_moment(0)),
                None => self.start_moment(0),
            }
    }

    fn at_span_stop(&self, i: usize) -> bool {
        let last_moment = self.end_moment(self.infos.len() - 1);
        self.end_moment(i)
            == match self.infos[i].tuplet {
                Some(tuplet) => rat_min(tuplet.tuplet_stop(), last_moment),
                None => last_moment,
            }
    }

    /// Splits the pattern after index `i`; returns a new pattern with the
    /// elements removed from this one.
    pub fn split_pattern(&mut self, i: usize, measure_length: Rational) -> BeamingPattern {
        let mut new_pattern =
            BeamingPattern::new((self.end_moment(i) - (self.infos[0].start_moment - self.measure_offset)).mod_rat(measure_length));

        for info in &self.infos[i + 1..] {
            new_pattern.add_stem(info.start_moment, info.invisible, info.duration, info.tuplet);
        }

        self.infos.truncate(i + 1);

        new_pattern
    }
}

#[cfg(test)]
mod tests {
    //! Replays the scenarios of `tests/cxx/beaming/harness.cc`, which
    //! records what upstream's `Beaming_pattern` computes (see `run.sh`
    //! there); any change here must be mirrored there.

    use std::fmt::Write;

    use lilytub_scheme::intern;

    use super::*;
    use crate::moment::Moment;
    use crate::prob::Prob;
    use crate::spring::harness::Rng;

    struct Tup {
        start: Rational,
        stop: Rational,
        num: u32,
        den: u32,
        parent: Option<usize>,
    }

    struct Stem {
        start: Rational,
        duration: Duration,
        invisible: bool,
        tuplet: Option<usize>,
    }

    fn rat(n: i64, d: i64) -> Rational {
        Rational::new(n, d)
    }

    struct Music {
        tups: Vec<Tup>,
        stems: Vec<Stem>,
    }

    impl Music {
        fn add_note(&mut self, r: &mut Rng, pos: &mut Rational, durlog: i32, dots: i32, factor: Rational, tuplet: Option<usize>) {
            let invisible = r.below(8) == 0;
            let duration = Duration::new(durlog, dots).compressed(factor);
            self.stems.push(Stem { start: *pos, duration, invisible, tuplet });
            *pos += duration.length();
        }

        /// Fills `units` units of 2^-unit_log (times `factor`) with notes
        /// and nested tuplets.
        #[allow(clippy::too_many_arguments)]
        fn gen_group(
            &mut self,
            r: &mut Rng,
            pos: &mut Rational,
            unit_log: i32,
            units: i32,
            factor: Rational,
            tuplet: Option<usize>,
            depth: i32,
        ) {
            // The tuplets that take the time of two units: the number of
            // notes, the number of notes they replace, and how much
            // shorter the notes are.
            const CHOICES: [[i32; 3]; 6] = [[3, 2, 0], [5, 4, 1], [6, 4, 1], [7, 4, 1], [3, 2, 0], [9, 8, 2]];

            let mut remaining = units;
            while remaining > 0 {
                let k = r.below(12);
                if k == 0 && depth < 2 && remaining >= 2 {
                    let [den, num, log_increment] = CHOICES[r.below(6) as usize];
                    let sub_log = unit_log + log_increment;
                    let len = rat(2, 1) / rat(1 << unit_log, 1) * factor;
                    let t = self.tups.len();
                    self.tups.push(Tup { start: *pos, stop: *pos + len, num: num as u32, den: den as u32, parent: tuplet });
                    self.gen_group(r, pos, sub_log, den, factor * rat(i64::from(num), i64::from(den)), Some(t), depth + 1);
                    remaining -= 2;
                } else if k == 1 && remaining >= 2 && unit_log >= 3 {
                    self.add_note(r, pos, unit_log - 1, 0, factor, tuplet);
                    remaining -= 2;
                } else if k == 2 && remaining >= 3 && unit_log >= 3 {
                    self.add_note(r, pos, unit_log - 1, 1, factor, tuplet);
                    remaining -= 3;
                } else if k == 3 && unit_log <= 5 {
                    self.add_note(r, pos, unit_log + 1, 0, factor, tuplet);
                    self.add_note(r, pos, unit_log + 1, 0, factor, tuplet);
                    remaining -= 1;
                } else if k == 4 && unit_log <= 4 {
                    self.add_note(r, pos, unit_log + 1, 1, factor, tuplet);
                    self.add_note(r, pos, unit_log + 2, 0, factor, tuplet);
                    remaining -= 1;
                } else {
                    self.add_note(r, pos, unit_log, 0, factor, tuplet);
                    remaining -= 1;
                }
            }
        }
    }

    fn dump(out: &mut String, p: &BeamingPattern) {
        for i in 0..p.infos.len() {
            // The rhythmic importance is not set for a pattern that is
            // too short to be beamed.
            let importance = if p.infos.len() > 1 { p.infos[i].rhythmic_importance } else { 0 };
            let _ = write!(out, " {},{},{}", p.beamlet_count(i, LEFT), p.beamlet_count(i, RIGHT), importance);
        }
    }

    fn scenario(seed: i32) -> String {
        let mut r = Rng::new(seed);
        let mut music = Music { tups: Vec::new(), stems: Vec::new() };

        // The options.
        const BASES: [[i64; 2]; 8] = [[1, 4], [1, 8], [1, 4], [1, 2], [1, 16], [3, 8], [1, 4], [3, 16]];
        let b = r.below(8) as usize;
        let beat_base = rat(BASES[b][0], BASES[b][1]);
        let nbeats = 1 + r.below(4);
        let mut beats: Vec<u32> = Vec::new();
        let mut total = 0;
        for _ in 0..nbeats {
            beats.push(1 + r.below(4));
            total += beats[beats.len() - 1];
        }
        let mut period = beat_base * rat(i64::from(total), 1);
        let pk = r.below(6);
        if pk == 0 {
            period = rat(1, 1);
        } else if pk == 1 {
            period = rat(3, 4);
        }

        let subdivide_beams = r.below(2) == 0;
        let strict_beat_beaming = r.below(4) == 0;
        let respect_incomplete_beams = r.below(3) == 0;
        const MINS: [[i64; 2]; 6] = [[0, 1], [1, 8], [1, 16], [1, 32], [1, 64], [0, 1]];
        let mn = r.below(6) as usize;
        const MAXS: [[i64; 2]; 8] = [[0, 0], [1, 4], [1, 8], [1, 16], [3, 8], [3, 16], [0, 0], [1, 2]];
        let mx = r.below(8) as usize;
        let options = BeamingOptions {
            subdivide_beams,
            strict_beat_beaming,
            respect_incomplete_beams,
            beat_structure: Value::list(&beats.iter().map(|beat| Value::int(i64::from(*beat))).collect::<Vec<_>>()),
            beat_base,
            period,
            minimum_subdivision_interval: rat(MINS[mn][0], MINS[mn][1]),
            maximum_subdivision_interval: if MAXS[mx][1] != 0 { rat(MAXS[mx][0], MAXS[mx][1]) } else { Rational::INFINITY },
        };

        // The music.  A negative start is what grace notes have.
        let mut pos = rat(0, 1);
        if r.below(8) == 0 {
            pos = rat(-i64::from(1 + r.below(16)), 16);
        }
        let ngroups = 1 + r.below(4);
        for _ in 0..ngroups {
            let unit_log = 3 + r.below(3) as i32;
            if r.below(3) == 0 {
                const CHOICES: [[i32; 2]; 8] = [[3, 2], [5, 4], [6, 4], [7, 4], [3, 2], [7, 8], [2, 3], [4, 3]];
                let [den, num] = CHOICES[r.below(8) as usize];
                let len = rat(i64::from(num), 1) / rat(1 << unit_log, 1);
                let t = music.tups.len();
                music.tups.push(Tup { start: pos, stop: pos + len, num: num as u32, den: den as u32, parent: None });
                music.gen_group(&mut r, &mut pos, unit_log, den, rat(i64::from(num), i64::from(den)), Some(t), 1);
            } else {
                let units = 1 + r.below(8) as i32;
                music.gen_group(&mut r, &mut pos, unit_log, units, rat(1, 1), None, 0);
            }
        }

        // A beam may start and end in the middle of a tuplet.
        if music.stems.len() > 3 && r.below(3) == 0 {
            let a = r.below(music.stems.len() as u32 - 2) as usize;
            music.stems.drain(..a);
        }
        if music.stems.len() > 3 && r.below(3) == 0 {
            let z = r.below(music.stems.len() as u32 - 2) as usize;
            music.stems.truncate(music.stems.len() - z);
        }

        let measure_offset = match r.below(4) {
            1 => rat(i64::from(r.below(32)), 16),
            2 => rat(i64::from(r.below(24)), 12),
            3 => rat(i64::from(r.below(64)), 32),
            _ => rat(0, 1),
        };

        let descriptions = describe(&music.tups);

        let mut p = BeamingPattern::new(measure_offset);
        for stem in &music.stems {
            p.add_stem(stem.start, stem.invisible, stem.duration, stem.tuplet.map(|t| descriptions[t]));
        }

        let mut q = None;
        if music.stems.len() >= 3 && r.below(4) == 0 {
            let i = r.below(music.stems.len() as u32 - 1) as usize;
            q = Some(p.split_pattern(i, period));
        }

        let mut out = format!("{seed}");
        p.beamify(&options).expect("beamify");
        dump(&mut out, &p);
        if let Some(mut q) = q {
            let _ = write!(out, " | {}/{}", q.measure_offset.numerator(), q.measure_offset.denominator());
            q.beamify(&options).expect("beamify");
            dump(&mut out, &q);
        }
        out
    }

    #[test]
    fn agrees_with_upstream() {
        lilytub_scheme::run(|| {
            let expected = include_str!("../../tests/cxx/beaming-pattern.expected");
            let mut count = 0;
            let mut failures = Vec::new();
            for line in expected.lines() {
                let seed: i32 = line.split(' ').next().expect("seed").parse().expect("seed");
                let actual = scenario(seed);
                if actual != line {
                    failures.push(format!("expected: {line}\n  actual: {actual}"));
                }
                count += 1;
            }
            assert_eq!(count, 6000);
            assert!(failures.is_empty(), "{} of {count} scenarios differ; the first:\n{}", failures.len(), failures[0]);
        });
    }

    /// The tuplets as the Tuplet_engraver describes them.
    fn describe(tups: &[Tup]) -> Vec<&'static TupletDescription> {
        let mut descriptions: Vec<&'static TupletDescription> = Vec::new();
        for tup in tups {
            let props = Value::list(&[
                Value::cons(intern("length"), Moment::from_main(tup.stop - tup.start).to_value()),
                Value::cons(intern("numerator"), Value::int(i64::from(tup.num))),
                Value::cons(intern("denominator"), Value::int(i64::from(tup.den))),
            ]);
            let ev = Prob::new_stream_event(Value::list(&[intern("tuplet-span-event")]), props);
            let description = TupletDescription::new(ev, Moment::from_main(tup.start)).expect("tuplet description");
            assert!(description.tuplet_start() == tup.start && description.tuplet_stop() == tup.stop);
            description.parent.set(tup.parent.map(|parent| descriptions[parent]));
            descriptions.push(description);
        }
        descriptions
    }

    /// The default settings of a time signature: a beat structure of
    /// `beats` in units of `1 / base`.
    fn meter(beats: &[i64], base: i64) -> BeamingOptions {
        BeamingOptions {
            beat_structure: Value::list(&beats.iter().map(|beat| Value::int(*beat)).collect::<Vec<_>>()),
            beat_base: rat(1, base),
            period: rat(beats.iter().sum(), base),
            ..BeamingOptions::default()
        }
    }

    /// A note (or, if `invisible`, a rest) of `1 / den` (times `factor`),
    /// starting at `start`, in the tuplet with the given index.
    fn note(start: Rational, den: i64, dots: i32, factor: Rational, invisible: bool, tuplet: Option<usize>) -> Stem {
        Stem { start, duration: Duration::new(intlog2(den), dots).compressed(factor), invisible, tuplet }
    }

    fn plain(start: Rational, den: i64) -> Stem {
        note(start, den, 0, rat(1, 1), false, None)
    }

    /// Beams the stems, and compares the beamlet counts with those GNU
    /// LilyPond 2.26.0 gives the stems of the beam (the lengths of the
    /// lists in the `beaming` property).  The outer sides of the first and
    /// the last stem are not compared: `Beam::set_beaming` clips them.
    fn check_beam(options: &BeamingOptions, measure_offset: Rational, tups: &[Tup], stems: &[Stem], expected: &[(u32, u32)]) {
        let descriptions = describe(tups);
        let mut p = BeamingPattern::new(measure_offset);
        for stem in stems {
            p.add_stem(stem.start, stem.invisible, stem.duration, stem.tuplet.map(|t| descriptions[t]));
        }
        p.beamify(options).expect("beamify");
        let mut actual: Vec<(u32, u32)> = (0..p.infos.len()).map(|i| (p.beamlet_count(i, LEFT), p.beamlet_count(i, RIGHT))).collect();
        let mut expected = expected.to_vec();
        let last = expected.len() - 1;
        actual[0].0 = 0;
        expected[0].0 = 0;
        actual[last].1 = 0;
        expected[last].1 = 0;
        assert_eq!(actual, expected);
    }

    /// What real LilyPond gives for hand-written music; the input is in
    /// the comments.
    #[test]
    fn agrees_with_lilypond() {
        lilytub_scheme::run(|| {
            let one = rat(1, 1);

            // \time 3/4 c'8[ c'16 c'16] c'16[ c'8 c'16] c'8.[ c'16 c'8]
            let m34 = meter(&[1, 1, 1], 4);
            check_beam(
                &m34,
                rat(0, 1),
                &[],
                &[plain(rat(0, 1), 8), plain(rat(1, 8), 16), plain(rat(3, 16), 16)],
                &[(1, 1), (1, 2), (2, 2)],
            );
            check_beam(
                &m34,
                rat(1, 4),
                &[],
                &[plain(rat(1, 4), 16), plain(rat(5, 16), 8), plain(rat(7, 16), 16)],
                &[(2, 2), (1, 1), (2, 2)],
            );
            check_beam(
                &m34,
                rat(1, 2),
                &[],
                &[note(rat(1, 2), 8, 1, one, false, None), plain(rat(11, 16), 16), plain(rat(3, 4), 8)],
                &[(1, 1), (2, 1), (1, 1)],
            );

            // \time 3/4 c'16[ r32 c'16]: the rest takes the beam count of
            // its least-beamed neighbour.
            check_beam(
                &m34,
                rat(0, 1),
                &[],
                &[plain(rat(0, 1), 16), note(rat(1, 16), 32, 0, one, true, None), plain(rat(3, 32), 16)],
                &[(2, 2), (2, 2), (2, 2)],
            );

            // \time 2/4 \set subdivideBeams = ##t c'32[ c' c' c' c' c' c' c']
            let m24 = meter(&[1, 1], 4);
            let subdivided = BeamingOptions { subdivide_beams: true, ..m24 };
            let thirty_seconds: Vec<Stem> = (0..8).map(|i| plain(rat(i, 32), 32)).collect();
            let subdivided_counts = [(3, 3), (3, 2), (2, 3), (3, 1), (1, 3), (3, 2), (2, 3), (3, 3)];
            check_beam(&subdivided, rat(0, 1), &[], &thirty_seconds, &subdivided_counts);

            // \time 2/4 \tuplet 3/2 { c'16[ c' c' } \tuplet 3/2 { c'16 c' c'] }
            let triplets = [
                Tup { start: rat(0, 1), stop: rat(1, 8), num: 2, den: 3, parent: None },
                Tup { start: rat(1, 8), stop: rat(1, 4), num: 2, den: 3, parent: None },
            ];
            let triplet_notes: Vec<Stem> = (0..6).map(|i| note(rat(i, 24), 16, 0, rat(2, 3), false, Some(i as usize / 3))).collect();
            check_beam(&m24, rat(0, 1), &triplets, &triplet_notes, &[(2, 2); 6]);
            // The same with subdivideBeams.
            check_beam(&subdivided, rat(0, 1), &triplets, &triplet_notes, &[(2, 2), (2, 2), (2, 1), (1, 2), (2, 2), (2, 2)]);

            // \time 4/4 \tuplet 3/2 { c'8[ \tuplet 3/2 { c'16 c' c' } c'8] }
            let m44 = meter(&[1, 1, 1, 1], 4);
            let nested = [
                Tup { start: rat(0, 1), stop: rat(1, 4), num: 2, den: 3, parent: None },
                Tup { start: rat(1, 12), stop: rat(1, 6), num: 2, den: 3, parent: Some(0) },
            ];
            check_beam(
                &m44,
                rat(0, 1),
                &nested,
                &[
                    note(rat(0, 1), 8, 0, rat(2, 3), false, Some(0)),
                    note(rat(1, 12), 16, 0, rat(4, 9), false, Some(1)),
                    note(rat(1, 9), 16, 0, rat(4, 9), false, Some(1)),
                    note(rat(5, 36), 16, 0, rat(4, 9), false, Some(1)),
                    note(rat(1, 6), 8, 0, rat(2, 3), false, Some(0)),
                ],
                &[(1, 1), (1, 2), (2, 2), (2, 1), (1, 1)],
            );

            // ... \tuplet 5/4 { c'16[ c' c'32 c' c'16 c'] }, a quarter into the measure.
            let quintuplet = [Tup { start: rat(1, 4), stop: rat(1, 2), num: 4, den: 5, parent: None }];
            let f = rat(4, 5);
            check_beam(
                &m44,
                rat(1, 4),
                &quintuplet,
                &[
                    note(rat(10, 40), 16, 0, f, false, Some(0)),
                    note(rat(12, 40), 16, 0, f, false, Some(0)),
                    note(rat(14, 40), 32, 0, f, false, Some(0)),
                    note(rat(15, 40), 32, 0, f, false, Some(0)),
                    note(rat(16, 40), 16, 0, f, false, Some(0)),
                    note(rat(18, 40), 16, 0, f, false, Some(0)),
                ],
                &[(2, 2), (2, 2), (2, 3), (3, 2), (2, 2), (2, 2)],
            );

            // \time 6/8 c'16 c' c' c' c' c' c'8. c'16 c'8 (automatic beams)
            let m68 = meter(&[3, 3], 8);
            let sixteenths: Vec<Stem> = (0..6).map(|i| plain(rat(i, 16), 16)).collect();
            check_beam(&m68, rat(0, 1), &[], &sixteenths, &[(2, 2); 6]);
            check_beam(
                &m68,
                rat(3, 8),
                &[],
                &[note(rat(3, 8), 8, 1, one, false, None), plain(rat(9, 16), 16), plain(rat(5, 8), 8)],
                &[(1, 1), (2, 1), (1, 1)],
            );

            // \time 4/4 \set subdivideBeams = ##t \set beamMaximumSubdivision = #1/8
            // \repeat unfold 16 c'32 (automatic beams: two of them)
            let limited = BeamingOptions { subdivide_beams: true, maximum_subdivision_interval: rat(1, 8), ..m44 };
            check_beam(&limited, rat(0, 1), &[], &thirty_seconds, &subdivided_counts);
            let second_beam: Vec<Stem> = (8..16).map(|i| plain(rat(i, 32), 32)).collect();
            check_beam(&limited, rat(1, 4), &[], &second_beam, &subdivided_counts);

            // \time 4/4 \set subdivideBeams = ##t \set respectIncompleteBeams = ##t
            // c'16[ c'32 c' c' c' c']
            let incomplete = BeamingOptions { subdivide_beams: true, respect_incomplete_beams: true, ..m44 };
            check_beam(
                &incomplete,
                rat(0, 1),
                &[],
                &[
                    plain(rat(0, 1), 16),
                    plain(rat(2, 32), 32),
                    plain(rat(3, 32), 32),
                    plain(rat(4, 32), 32),
                    plain(rat(5, 32), 32),
                    plain(rat(6, 32), 32),
                ],
                &[(2, 2), (2, 3), (3, 2), (2, 3), (3, 2), (3, 3)],
            );

            // \time 4/4 \set strictBeatBeaming = ##t c'8[ c'16 c'8 c'16 c'8]
            let strict = BeamingOptions { strict_beat_beaming: true, ..m44 };
            check_beam(
                &strict,
                rat(0, 1),
                &[],
                &[plain(rat(0, 1), 8), plain(rat(1, 8), 16), plain(rat(3, 16), 8), plain(rat(5, 16), 16), plain(rat(3, 8), 8)],
                &[(1, 1), (1, 2), (1, 1), (2, 1), (1, 1)],
            );
        });
    }

    #[test]
    fn short_patterns_and_splitting() {
        lilytub_scheme::run(|| {
            let options = meter(&[1, 1], 4);

            // One stem, or none: nothing to do.
            let mut p = BeamingPattern::new(rat(0, 1));
            p.beamify(&options).expect("beamify");
            p.add_stem(rat(0, 1), false, Duration::new(5, 0), None);
            p.beamify(&options).expect("beamify");
            assert_eq!((p.beamlet_count(0, LEFT), p.beamlet_count(0, RIGHT)), (3, 3));
            assert_eq!(p.start_moment(0), rat(0, 1));
            assert_eq!(p.end_moment(0), rat(1, 32));

            // Splitting after the fourth of eight 32nd notes gives two
            // patterns; the second starts an eighth into the measure.
            let mut p = BeamingPattern::new(rat(0, 1));
            for i in 0..8 {
                p.add_stem(rat(i, 32), false, Duration::new(5, 0), None);
            }
            let q = p.split_pattern(3, rat(1, 2));
            assert_eq!(p.infos.len(), 4);
            assert_eq!(q.infos.len(), 4);
            assert_eq!(q.measure_offset, rat(1, 8));
            assert_eq!(q.start_moment(0), rat(1, 8));
        });
    }

    /// `tuplet_start` and `tuplet_stop` are in grace time if either end
    /// of the tuplet is.
    #[test]
    fn tuplets_in_grace_time() {
        lilytub_scheme::run(|| {
            let event = |length: Moment| {
                let props = Value::list(&[
                    Value::cons(intern("length"), length.to_value()),
                    Value::cons(intern("numerator"), Value::int(2)),
                    Value::cons(intern("denominator"), Value::int(3)),
                ]);
                Prob::new_stream_event(Value::list(&[intern("tuplet-span-event")]), props)
            };
            // A tuplet in main time.
            let main = TupletDescription::new(event(Moment::from_main(rat(1, 4))), Moment::from_main(rat(3, 4))).expect("tuplet");
            assert_eq!((main.tuplet_start(), main.tuplet_stop(), main.tuplet_length()), (rat(3, 4), rat(1, 1), rat(1, 4)));
            assert_eq!((main.numerator, main.denominator), (2, 3));
            // A tuplet of grace notes: its length, given in main time,
            // counts as grace time.
            let now = Moment::new(rat(1, 1), rat(-1, 4));
            let grace = TupletDescription::new(event(Moment::from_main(rat(1, 8))), now).expect("tuplet");
            assert_eq!(grace.stop_moment, Moment::new(rat(1, 1), rat(-1, 8)));
            assert_eq!((grace.tuplet_start(), grace.tuplet_stop()), (rat(-1, 4), rat(-1, 8)));
            // Equality is by time span, parent and ratio.
            let same = TupletDescription::new(event(Moment::from_main(rat(1, 8))), now).expect("tuplet");
            assert!(grace == same && main != grace);
            same.parent.set(Some(main));
            assert!(grace != same);
            // A numerator that is no number is an error.
            let bad = Prob::new_stream_event(Value::NIL, Value::NIL);
            assert!(TupletDescription::new(bad, now).is_err());
        });
    }

    #[test]
    fn empty_beat_structure_is_an_error() {
        lilytub_scheme::run(|| {
            // Upstream takes the car of the empty list.
            let mut p = BeamingPattern::new(rat(0, 1));
            p.add_stem(rat(0, 1), false, Duration::new(3, 0), None);
            p.add_stem(rat(1, 8), false, Duration::new(4, 0), None);
            p.add_stem(rat(3, 16), false, Duration::new(3, 0), None);
            assert!(p.beamify(&BeamingOptions::default()).is_err());
        });
    }

    #[test]
    fn logarithms() {
        assert_eq!(intlog2(1), 0);
        assert_eq!(intlog2(2), 1);
        assert_eq!(intlog2(3), 1);
        assert_eq!(intlog2(64), 6);
        assert_eq!(rhythmic_importance_for_position(rat(1, 8)), 1);
        assert_eq!(rhythmic_importance_for_position(rat(3, 8)), 1);
        assert_eq!(rhythmic_importance_for_position(rat(2, 1)), -3);
        assert_eq!(rhythmic_importance_for_length(rat(3, 16)), 1);
        assert_eq!(rhythmic_importance_for_length(Rational::INFINITY), -3);
    }
}
