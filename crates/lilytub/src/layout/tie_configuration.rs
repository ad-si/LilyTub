//! A candidate position of a tie, and of the ties of a chord
//! (lily/tie-configuration.cc, lily/include/tie-configuration.hh).

use std::ops::{Index, IndexMut};

use crate::bezier::slur_shape;
use crate::layout::prelude::*;
use crate::layout::slur_scoring::format_2f;
use crate::layout::tie_details::TieDetails;
use crate::misc::contract;

/// `Tie_configuration`.
#[derive(Clone, Debug)]
pub struct TieConfiguration {
    score_card: String,
    score: f64,
    scored: bool,

    pub position: i32,
    pub dir: Direction,
    pub delta_y: f64,
    pub column_ranks: Drul<i32>,

    /// computed.
    pub attachment_x: Interval,
}

impl Default for TieConfiguration {
    fn default() -> TieConfiguration {
        TieConfiguration::new()
    }
}

impl TieConfiguration {
    /// `Tie_configuration::Tie_configuration`.
    pub fn new() -> TieConfiguration {
        TieConfiguration {
            score_card: String::new(),
            score: 0.0,
            scored: false,
            position: 0,
            dir: CENTER,
            delta_y: 0.0,
            column_ranks: Drul::new(0, 0),
            attachment_x: Interval::EMPTY,
        }
    }

    pub fn score(&self) -> f64 {
        self.score
    }

    pub fn card(&self) -> String {
        self.score_card.clone()
    }

    pub fn is_scored(&self) -> bool {
        self.scored
    }

    pub fn set_scored(&mut self) {
        self.scored = true;
    }

    /// `Tie_configuration::center_tie_vertically`.
    pub fn center_tie_vertically(&mut self, details: &TieDetails) {
        let b = self.get_untransformed_bezier(details);
        let middle = b.curve_point(0.5);
        let edge = b.curve_point(0.0);
        let center = (edge[Axis::Y] + middle[Axis::Y]) / 2.0;

        self.delta_y = -self.dir.sign() * center;
    }

    /// `Tie_configuration::get_transformed_bezier`.
    pub fn get_transformed_bezier(&self, details: &TieDetails) -> Bezier {
        let mut b = self.get_untransformed_bezier(details);

        b.scale(1.0, self.dir.sign());
        b.translate(Offset::new(self.attachment_x.at(LEFT), contract(details.staff_space * 0.5, f64::from(self.position), self.delta_y)));

        b
    }

    /// `Tie_configuration::get_untransformed_bezier`: the bezier with its
    /// left control at (0,0).
    pub fn get_untransformed_bezier(&self, details: &TieDetails) -> Bezier {
        let mut l = self.attachment_x.length();
        if !l.is_finite() {
            warn::programming_error("Inf or NaN encountered", "");
            l = 1.0;
        }
        slur_shape(l, details.height_limit, details.ratio)
    }

    /// `Tie_configuration::column_span_length`.
    pub fn column_span_length(&self) -> i32 {
        self.column_ranks[RIGHT] - self.column_ranks[LEFT]
    }

    /// `Tie_configuration::distance`.
    pub fn distance(a: &TieConfiguration, b: &TieConfiguration) -> f64 {
        let d = f64::from(3 * (a.position - b.position));
        if d < 0.0 { d + f64::from(2 + (b.dir.0 - a.dir.0)) } else { d + f64::from(2 + (a.dir.0 - b.dir.0)) }
    }

    /// `Tie_configuration::add_score`.
    pub fn add_score(&mut self, s: f64, desc: &str) {
        assert!(!self.scored, "Tie_configuration::add_score: the configuration is scored already");
        self.score += s;
        if s != 0.0 {
            self.score_card += &format!("{desc}={} ", format_2f(s));
        }
    }

    /// `Tie_configuration::height`.
    pub fn height(&self, details: &TieDetails) -> f64 {
        let l = self.attachment_x.length();

        slur_shape(l, details.height_limit, details.ratio).curve_point(0.5)[Axis::Y]
    }
}

/// `Ties_configuration`: the configurations of the ties of a chord, from
/// bottom to top, with the scores that concern them together.
#[derive(Clone, Debug, Default)]
pub struct TiesConfiguration {
    configs: Vec<TieConfiguration>,
    score: f64,
    score_card: String,
    scored: bool,
    tie_score_cards: Vec<String>,
}

impl TiesConfiguration {
    /// `Ties_configuration::Ties_configuration`.
    pub fn new() -> TiesConfiguration {
        TiesConfiguration::default()
    }

    pub fn is_scored(&self) -> bool {
        self.scored
    }

    pub fn set_scored(&mut self) {
        self.scored = true;
    }

    /// `Ties_configuration::reset_score`.
    pub fn reset_score(&mut self) {
        self.score = 0.0;
        self.scored = false;
        self.score_card.clear();
        self.tie_score_cards.clear();
    }

    /// `Ties_configuration::add_tie_score`.
    pub fn add_tie_score(&mut self, s: f64, i: usize, desc: &str) {
        assert!(!self.scored, "Ties_configuration::add_tie_score: the configuration is scored already");
        self.score += s;
        if s != 0.0 {
            while self.tie_score_cards.len() < self.size() {
                self.tie_score_cards.push(String::new());
            }

            self.tie_score_cards[i] += &format!("{desc}={} ", format_2f(s));
        }
    }

    /// `Ties_configuration::add_score`.
    pub fn add_score(&mut self, s: f64, desc: &str) {
        assert!(!self.scored, "Ties_configuration::add_score: the configuration is scored already");
        self.score += s;
        if s != 0.0 {
            self.score_card += &format!("{desc}={} ", format_2f(s));
        }
    }

    /// `Ties_configuration::score`.
    pub fn score(&self) -> f64 {
        self.score
    }

    /// `Ties_configuration::card`.
    pub fn card(&self) -> String {
        self.score_card.clone()
    }

    /// `Ties_configuration::tie_card`.  Upstream reads beyond the end of
    /// its vector when no tie has got a score yet; that is an empty card
    /// here.
    pub fn tie_card(&self, i: usize) -> String {
        self.tie_score_cards.get(i).cloned().unwrap_or_default()
    }

    /// `Ties_configuration::complete_tie_card`.
    pub fn complete_tie_card(&self, i: usize) -> String {
        let conf = &self[i];
        let mut s = format!("{} ({}) {}: ", conf.position, format_2f(conf.delta_y), if conf.dir == UP { 'u' } else { 'd' });
        s += &conf.card();
        s += &self.tie_card(i);

        // this is a little awkward, but we must decide where to put
        // aggregrates.
        if i == 0 {
            s += &self.card();
        }

        if i + 1 == self.size() {
            s += &format!("TOTAL={}", format_2f(self.score()));
        }

        s
    }

    /// `Ties_configuration::complete_score_card`, for use in a debugger.
    pub fn complete_score_card(&self) -> String {
        let mut s = String::new();
        for i in 0..self.size() {
            s += &self.complete_tie_card(i);
        }

        s
    }

    // The exposed subset of the vector interface.

    pub fn size(&self) -> usize {
        self.configs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.configs.is_empty()
    }

    pub fn push(&mut self, conf: TieConfiguration) {
        self.configs.push(conf);
    }

    pub fn front(&self) -> &TieConfiguration {
        self.configs.first().expect("a tie configuration")
    }

    pub fn front_mut(&mut self) -> &mut TieConfiguration {
        self.configs.first_mut().expect("a tie configuration")
    }

    pub fn back(&self) -> &TieConfiguration {
        self.configs.last().expect("a tie configuration")
    }

    pub fn back_mut(&mut self) -> &mut TieConfiguration {
        self.configs.last_mut().expect("a tie configuration")
    }

    pub fn iter(&self) -> std::slice::Iter<'_, TieConfiguration> {
        self.configs.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, TieConfiguration> {
        self.configs.iter_mut()
    }
}

impl Index<usize> for TiesConfiguration {
    type Output = TieConfiguration;
    fn index(&self, i: usize) -> &TieConfiguration {
        &self.configs[i]
    }
}

impl IndexMut<usize> for TiesConfiguration {
    fn index_mut(&mut self, i: usize) -> &mut TieConfiguration {
        &mut self.configs[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conf(position: i32, dir: Direction, left: f64, right: f64) -> TieConfiguration {
        let mut c = TieConfiguration::new();
        c.position = position;
        c.dir = dir;
        c.attachment_x = Interval::new(left, right);
        c
    }

    #[test]
    fn distance() {
        let a = conf(2, UP, 0.0, 1.0);
        let b = conf(0, DOWN, 0.0, 1.0);
        assert_eq!(TieConfiguration::distance(&a, &b), 10.0);
        assert_eq!(TieConfiguration::distance(&b, &a), -2.0);
        assert_eq!(TieConfiguration::distance(&a, &a), 2.0);
    }

    #[test]
    fn beziers() {
        let details = TieDetails::new();
        let mut c = conf(3, DOWN, 2.0, 6.0);
        c.delta_y = 0.25;
        let shape = slur_shape(4.0, 1.0, 0.333);
        assert_eq!(c.get_untransformed_bezier(&details), shape);
        assert_eq!(c.height(&details), shape.curve_point(0.5)[Axis::Y]);
        let b = c.get_transformed_bezier(&details);
        assert_eq!(b.control[0], Offset::new(2.0, 1.75));
        assert_eq!(b.control[3], Offset::new(6.0, 1.75));
        assert_eq!(b.control[1][Axis::Y], 1.75 - shape.control[1][Axis::Y]);
        c.center_tie_vertically(&details);
        assert_eq!(c.delta_y, shape.curve_point(0.5)[Axis::Y] / 2.0);
        assert_eq!(c.column_span_length(), 0);
        // An empty attachment has length 0.
        let empty = TieConfiguration::new();
        assert_eq!(empty.get_untransformed_bezier(&details), slur_shape(0.0, 1.0, 0.333));
    }

    #[test]
    fn score_cards() {
        let mut ties = TiesConfiguration::new();
        let mut low = conf(-1, DOWN, 0.0, 2.0);
        low.add_score(0.0, "nothing");
        low.add_score(1.5, "minlength");
        low.set_scored();
        assert!(low.is_scored());
        assert_eq!(low.score(), 1.5);
        ties.push(low);
        ties.push(conf(1, UP, 0.0, 2.0));
        assert_eq!(ties.complete_score_card(), "-1 (0.00) d: minlength=1.50 1 (0.00) u: TOTAL=0.00");
        ties.add_tie_score(1.5, 0, "conf");
        ties.add_tie_score(0.0, 1, "conf");
        ties.add_tie_score(2.25, 1, "vdist");
        ties.add_score(100.0, "monotone edge");
        ties.add_score(0.0, "tietie edge");
        assert_eq!(ties.score(), 103.75);
        assert_eq!(ties.complete_tie_card(0), "-1 (0.00) d: minlength=1.50 conf=1.50 monotone edge=100.00 ");
        assert_eq!(ties.complete_tie_card(1), "1 (0.00) u: vdist=2.25 TOTAL=103.75");
        ties.set_scored();
        ties.reset_score();
        assert!(!ties.is_scored());
        assert_eq!((ties.score(), ties.card(), ties.tie_card(1)), (0.0, String::new(), String::new()));
        assert_eq!(ties.size(), 2);
        assert_eq!((ties.front().position, ties.back().position), (-1, 1));
    }
}
