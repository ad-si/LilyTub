//! The LALR(1) parser engine: a port of bison's `yyparse` skeleton for a
//! pure parser with locations, running the tables generated at build time.
//!
//! It keeps bison's observable behaviour: a state whose only action is one
//! reduction does not read a lookahead token, semantic actions may inspect
//! and clear the lookahead, and syntax errors are recovered from through
//! `error` productions with the usual three-token rule.

use lilytub_scheme::{R, Value};

use super::tables::{ACTIONS, DEFAULT_REDUCTIONS, GOTOS, RULES, TERMINAL_DISPLAY, tok};
use crate::input::Input;

/// The lookahead token (`yychar`, `yylval`, `yylloc`).
pub struct Lookahead {
    /// `None` is bison's `YYEMPTY`.
    pub token: Option<u16>,
    pub value: Value,
    pub loc: Input,
}

/// What a semantic action can see and change.
pub struct Frame<'a> {
    values: &'a mut [Value],
    locs: &'a [Input],
    len: usize,
    /// `@$`: the location of the reduced symbol.
    pub loc: Input,
    pub lookahead: &'a mut Lookahead,
}

impl Frame<'_> {
    /// `$i`.  Indices of zero or less reach below the rule's symbols, as
    /// mid-rule actions need.
    pub fn v(&self, i: isize) -> Value {
        self.values[(self.values.len() as isize - self.len as isize + i - 1) as usize]
    }

    /// Assigns to `$i`, i.e. to the value stack itself.  Mid-rule actions
    /// do this to change a symbol of the enclosing rule; the new value is
    /// also what error recovery sees if the rule is never completed.
    pub fn set_v(&mut self, i: isize, value: Value) {
        let index = (self.values.len() as isize - self.len as isize + i - 1) as usize;
        self.values[index] = value;
    }

    /// `@i`.
    pub fn l(&self, i: isize) -> Input {
        self.locs[(self.locs.len() as isize - self.len as isize + i - 1) as usize]
    }

    /// Number of symbols on the right-hand side.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

pub trait Host {
    /// `yylex`: the next token, its value and its location.
    fn lex(&mut self) -> R<(u16, Value, Input)>;

    /// Runs the semantic action of `rule` and returns `$$`.
    fn reduce(&mut self, rule: usize, frame: &mut Frame) -> R<Value>;

    /// `yyerror`.
    fn syntax_error(&mut self, loc: &Input, message: &str);
}

fn explicit_action(state: usize, token: u16) -> Option<i32> {
    let row = ACTIONS[state];
    row.binary_search_by_key(&token, |(t, _)| *t).ok().map(|i| row[i].1)
}

fn goto(state: usize, nonterminal: u16) -> usize {
    let row = GOTOS[state];
    let i = row.binary_search_by_key(&nonterminal, |(n, _)| *n).expect("goto entry");
    row[i].1 as usize
}

/// bison's verbose message: the unexpected token and, if there are at
/// most four, the tokens that would have been accepted.
fn error_message(state: usize, token: Option<u16>) -> String {
    let Some(token) = token else { return "syntax error".to_owned() };
    let mut message = format!("syntax error, unexpected {}", TERMINAL_DISPLAY[token as usize]);
    let expected: Vec<&str> =
        ACTIONS[state].iter().filter(|(t, action)| *t != tok::ERROR && *action != 0).map(|(t, _)| TERMINAL_DISPLAY[*t as usize]).collect();
    if !expected.is_empty() && expected.len() <= 4 {
        for (i, name) in expected.iter().enumerate() {
            message.push_str(if i == 0 { ", expecting " } else { " or " });
            message.push_str(name);
        }
    }
    message
}

/// Stores a location at stack depth `index`, keeping one slot above it.
fn push_loc(locs: &mut Vec<Input>, index: usize, loc: Input) {
    while locs.len() < index + 2 {
        locs.push(Input::default());
    }
    locs[index] = loc;
}

/// Runs the parser to completion.  Returns whether the input was accepted
/// (as opposed to aborted after an unrecoverable syntax error).
pub fn parse<H: Host>(host: &mut H) -> R<bool> {
    let mut states: Vec<usize> = vec![0];
    let mut values: Vec<Value> = vec![Value::UNSPECIFIED];
    // Like bison's array-based stack, popped locations stay in place: the
    // location of an empty rule starts at the stale slot above the top,
    // which upstream's YYLLOC_DEFAULT reads.
    let mut locs: Vec<Input> = vec![Input::default(), Input::default()];
    let mut lookahead = Lookahead { token: None, value: Value::UNSPECIFIED, loc: Input::default() };
    // Number of tokens to shift before error messages are enabled again.
    let mut error_status = 0u8;

    loop {
        let state = *states.last().expect("state stack");
        let mut action: Option<i32> = None;
        if !ACTIONS[state].is_empty() {
            if lookahead.token.is_none() {
                let (token, value, loc) = host.lex()?;
                lookahead = Lookahead { token: Some(token), value, loc };
            }
            action = explicit_action(state, lookahead.token.expect("lookahead"));
        }
        let reduction = match action {
            Some(a) if a > 0 => {
                // Shift.
                error_status = error_status.saturating_sub(1);
                states.push((a - 1) as usize);
                values.push(lookahead.value);
                push_loc(&mut locs, states.len() - 1, lookahead.loc);
                lookahead.token = None;
                continue;
            }
            Some(a) if a < 0 => Some((-a - 1) as usize),
            Some(_) => None,
            None => match DEFAULT_REDUCTIONS[state] {
                -1 => None,
                rule => Some(rule as usize),
            },
        };

        if let Some(rule) = reduction {
            if rule == 0 {
                return Ok(true);
            }
            let (lhs, len) = RULES[rule];
            let len = len as usize;
            // YYLLOC_DEFAULT as upstream defines it: from the start of the
            // first symbol to the end of the last.  For an empty rule the
            // "first symbol" is the stale slot above the stack top.
            let top = states.len() - 1;
            let loc = Input::spanning(&locs[top + 1 - len], &locs[top]);
            let mut frame = Frame { values: &mut values, locs: &locs[..=top], len, loc, lookahead: &mut lookahead };
            let value = host.reduce(rule, &mut frame)?;
            let loc = frame.loc;
            states.truncate(states.len() - len);
            values.truncate(values.len() - len);
            let below = *states.last().expect("state stack");
            states.push(goto(below, lhs));
            values.push(value);
            push_loc(&mut locs, states.len() - 1, loc);
            continue;
        }

        // Syntax error.
        if error_status == 0 {
            let message = error_message(state, lookahead.token);
            host.syntax_error(&lookahead.loc, &message);
        }
        if error_status == 3 {
            // An error right after recovering: discard the offending token.
            match lookahead.token {
                Some(tok::END_OF_FILE) => return Ok(false),
                _ => lookahead.token = None,
            }
        }
        error_status = 3;
        // Pop states until one can shift the error token.
        let error_loc_start = lookahead.loc;
        loop {
            let state = *states.last().expect("state stack");
            if let Some(a) = explicit_action(state, tok::ERROR)
                && a > 0
            {
                states.push((a - 1) as usize);
                values.push(lookahead.value);
                push_loc(&mut locs, states.len() - 1, error_loc_start);
                break;
            }
            if states.len() == 1 {
                return Ok(false);
            }
            states.pop();
            values.pop();
        }
    }
}
