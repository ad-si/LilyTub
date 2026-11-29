//! A bison-compatible LALR(1) parser table generator.
//!
//! LilyPond's grammar relies on details of how bison builds and runs its
//! parsers: precedence-based conflict resolution, default reductions, and
//! the fact that a state whose only action is one reduction does not
//! fetch a lookahead token.  This crate reproduces those rules so that
//! the upstream grammar can be used unchanged.
//!
//! The input is the line-based grammar format written by
//! `scripts/extract-grammar.py`:
//!
//! ```text
//! %token NAME ["alias"]
//! %left|%right|%nonassoc SYMBOL...
//! %start SYMBOL
//! N LHS: SYMBOL... [%prec SYMBOL]
//! ```

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Sym {
    /// Terminal, by index into [`Grammar::terminals`].
    T(u16),
    /// Nonterminal, by index into [`Grammar::nonterminals`].
    N(u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assoc {
    Left,
    Right,
    NonAssoc,
    /// `%precedence`: a level without associativity.
    Precedence,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub lhs: u16,
    pub rhs: Vec<Sym>,
    /// Terminal whose precedence the rule takes, if any.
    pub prec: Option<u16>,
}

pub const T_END: u16 = 0;
pub const T_ERROR: u16 = 1;
/// bison's `$undefined` (YYUNDEFTOK): what characters that are no
/// terminal of the grammar translate to.
pub const T_UNDEF: u16 = 2;

pub struct Grammar {
    /// `$end`, `error`, then declared tokens and character literals.
    pub terminals: Vec<String>,
    /// Human-readable names for error messages.
    pub display: Vec<String>,
    /// `$accept` first.
    pub nonterminals: Vec<String>,
    /// Rule 0 is `$accept: start $end`; the others keep their numbers
    /// from the grammar file.
    pub rules: Vec<Rule>,
    /// Precedence level (0 for none) and associativity of each terminal.
    pub prec: Vec<(u16, Assoc)>,
}

fn unquote(alias: &str) -> String {
    let inner = &alias[1..alias.len() - 1];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Grammar {
    pub fn parse(text: &str) -> Result<Grammar, String> {
        let mut terminals = vec!["$end".to_owned(), "error".to_owned(), "$undefined".to_owned()];
        let mut display = vec!["end of input".to_owned(), "error".to_owned(), "invalid token".to_owned()];
        let mut term_index: HashMap<String, u16> = HashMap::new();
        term_index.insert("error".to_owned(), T_ERROR);
        let mut prec_decls: Vec<(Assoc, Vec<String>)> = Vec::new();
        let mut start: Option<String> = None;
        let mut raw_rules: Vec<(usize, String, Vec<String>, Option<String>)> = Vec::new();

        for (lineno, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |msg: &str| format!("grammar line {}: {msg}", lineno + 1);
            if let Some(rest) = line.strip_prefix("%token ") {
                let (name, alias) = match rest.split_once(' ') {
                    Some((n, a)) if a.trim().starts_with('"') => (n, Some(a.trim())),
                    Some(_) => return Err(err("expected one token per %token line")),
                    None => (rest, None),
                };
                // The end-of-input token is declared with number 0 upstream.
                if name == "END_OF_FILE" {
                    term_index.insert(name.to_owned(), T_END);
                    continue;
                }
                term_index.insert(name.to_owned(), terminals.len() as u16);
                terminals.push(name.to_owned());
                display.push(alias.map_or_else(|| name.to_owned(), unquote));
            } else if let Some(rest) = line.strip_prefix("%start ") {
                start = Some(rest.trim().to_owned());
            } else if line.starts_with('%') {
                let (word, rest) = line.split_once(' ').ok_or_else(|| err("malformed declaration"))?;
                let assoc = match word {
                    "%left" => Assoc::Left,
                    "%right" => Assoc::Right,
                    "%nonassoc" => Assoc::NonAssoc,
                    "%precedence" => Assoc::Precedence,
                    _ => return Err(err("unknown declaration")),
                };
                prec_decls.push((assoc, rest.split_whitespace().map(str::to_owned).collect()));
            } else {
                let (head, body) = line.split_once(':').ok_or_else(|| err("expected a rule"))?;
                let (number, lhs) = head.trim().split_once(' ').ok_or_else(|| err("expected `N lhs:`"))?;
                let number: usize = number.parse().map_err(|_| err("bad rule number"))?;
                let mut rhs = Vec::new();
                let mut prec = None;
                let mut words = body.split_whitespace();
                while let Some(w) = words.next() {
                    if w == "%prec" {
                        prec = Some(words.next().ok_or_else(|| err("missing symbol after %prec"))?.to_owned());
                    } else {
                        rhs.push(w.to_owned());
                    }
                }
                raw_rules.push((number, lhs.to_owned(), rhs, prec));
            }
        }

        let mut nonterminals = vec!["$accept".to_owned()];
        let mut nt_index: HashMap<String, u16> = HashMap::new();
        for (_, lhs, _, _) in &raw_rules {
            if !nt_index.contains_key(lhs) {
                nt_index.insert(lhs.clone(), nonterminals.len() as u16);
                nonterminals.push(lhs.clone());
            }
        }
        // Any other symbol is a terminal: a character literal, or a token
        // that only appears in precedence declarations.
        let mut terminal = |name: &str| -> u16 {
            if let Some(&t) = term_index.get(name) {
                return t;
            }
            let t = terminals.len() as u16;
            term_index.insert(name.to_owned(), t);
            terminals.push(name.to_owned());
            // Character tokens are displayed with their quotes, as bison does.
            display.push(name.to_owned());
            t
        };

        let start = start.or_else(|| raw_rules.first().map(|r| r.1.clone())).ok_or("empty grammar")?;
        let start_nt = *nt_index.get(&start).ok_or_else(|| format!("start symbol `{start}' has no rules"))?;
        let max_number = raw_rules.iter().map(|r| r.0).max().unwrap_or(0);
        let mut rules: Vec<Option<Rule>> = vec![None; max_number + 1];
        rules[0] = Some(Rule { lhs: 0, rhs: vec![Sym::N(start_nt), Sym::T(T_END)], prec: None });
        for (number, lhs, rhs, prec) in &raw_rules {
            let rhs: Vec<Sym> = rhs
                .iter()
                .map(|name| match nt_index.get(name) {
                    Some(&n) => Sym::N(n),
                    None => Sym::T(terminal(name)),
                })
                .collect();
            let prec = match prec {
                Some(name) => Some(terminal(name)),
                // The last terminal of the rule, whether or not it has a
                // declared precedence.
                None => rhs.iter().rev().find_map(|s| match s {
                    Sym::T(t) => Some(*t),
                    Sym::N(_) => None,
                }),
            };
            if rules[*number].is_some() {
                return Err(format!("duplicate rule number {number}"));
            }
            rules[*number] = Some(Rule { lhs: nt_index[lhs], rhs, prec });
        }
        let mut prec_table: Vec<(String, u16, Assoc)> = Vec::new();
        for (level, (assoc, names)) in prec_decls.iter().enumerate() {
            for name in names {
                prec_table.push((name.clone(), level as u16 + 1, *assoc));
            }
        }
        for (name, _, _) in &prec_table {
            terminal(name);
        }
        let mut prec = vec![(0u16, Assoc::Precedence); terminals.len()];
        for (name, level, assoc) in prec_table {
            prec[term_index[&name] as usize] = (level, assoc);
        }
        let rules: Vec<Rule> =
            rules.into_iter().enumerate().map(|(i, r)| r.ok_or(format!("missing rule number {i}"))).collect::<Result<_, _>>()?;
        Ok(Grammar { terminals, display, nonterminals, rules, prec })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Shift(u32),
    Reduce(u32),
    /// Explicit error from a `%nonassoc` conflict.
    Error,
}

pub struct State {
    /// Explicit actions by terminal, sorted.
    pub actions: Vec<(u16, Action)>,
    /// Reduction to perform when the lookahead has no explicit action.
    pub default_reduction: Option<u32>,
    /// Gotos by nonterminal, sorted.
    pub gotos: Vec<(u16, u32)>,
}

pub struct Tables {
    pub states: Vec<State>,
    /// Descriptions of conflicts that precedence did not resolve.
    pub conflicts: Vec<String>,
}

type Bits = Vec<u64>;

fn set_bit(bits: &mut Bits, i: usize) -> bool {
    let (w, b) = (i / 64, 1u64 << (i % 64));
    let fresh = bits[w] & b == 0;
    bits[w] |= b;
    fresh
}

fn has_bit(bits: &Bits, i: usize) -> bool {
    bits[i / 64] & (1u64 << (i % 64)) != 0
}

fn union_into(dst: &mut Bits, src: &Bits) -> bool {
    let mut changed = false;
    for (d, s) in dst.iter_mut().zip(src) {
        let merged = *d | *s;
        changed |= merged != *d;
        *d = merged;
    }
    changed
}

struct Builder<'g> {
    g: &'g Grammar,
    /// Index of the first item of each rule; item = rule start + dot.
    rule_start: Vec<u32>,
    item_rule: Vec<u32>,
    rules_of: Vec<Vec<u32>>,
    nullable: Vec<bool>,
    first: Vec<Bits>,
    words: usize,
}

struct Lr0State {
    kernel: Vec<u32>,
    transitions: BTreeMap<Sym, u32>,
}

impl<'g> Builder<'g> {
    fn new(g: &'g Grammar) -> Builder<'g> {
        let mut rule_start = Vec::with_capacity(g.rules.len());
        let mut item_rule = Vec::new();
        for (r, rule) in g.rules.iter().enumerate() {
            rule_start.push(item_rule.len() as u32);
            for _ in 0..=rule.rhs.len() {
                item_rule.push(r as u32);
            }
        }
        let mut rules_of = vec![Vec::new(); g.nonterminals.len()];
        for (r, rule) in g.rules.iter().enumerate() {
            rules_of[rule.lhs as usize].push(r as u32);
        }
        // One extra bit for the dummy lookahead used during propagation.
        let words = (g.terminals.len() + 1).div_ceil(64);
        let mut b = Builder { g, rule_start, item_rule, rules_of, nullable: vec![false; g.nonterminals.len()], first: Vec::new(), words };
        b.compute_first();
        b
    }

    fn compute_first(&mut self) {
        let g = self.g;
        let mut first = vec![vec![0u64; self.words]; g.nonterminals.len()];
        let mut changed = true;
        while changed {
            changed = false;
            for rule in &g.rules {
                let lhs = rule.lhs as usize;
                let mut all_nullable = true;
                for sym in &rule.rhs {
                    match *sym {
                        Sym::T(t) => {
                            changed |= set_bit(&mut first[lhs], t as usize);
                            all_nullable = false;
                        }
                        Sym::N(n) => {
                            let src = first[n as usize].clone();
                            changed |= union_into(&mut first[lhs], &src);
                            all_nullable = self.nullable[n as usize];
                        }
                    }
                    if !all_nullable {
                        break;
                    }
                }
                if all_nullable && !self.nullable[lhs] {
                    self.nullable[lhs] = true;
                    changed = true;
                }
            }
        }
        self.first = first;
    }

    fn item(&self, rule: u32, dot: usize) -> u32 {
        self.rule_start[rule as usize] + dot as u32
    }

    fn dot_of(&self, item: u32) -> usize {
        (item - self.rule_start[self.item_rule[item as usize] as usize]) as usize
    }

    /// The symbol after the dot, if any.
    fn next_sym(&self, item: u32) -> Option<Sym> {
        let rule = &self.g.rules[self.item_rule[item as usize] as usize];
        rule.rhs.get(self.dot_of(item)).copied()
    }

    /// All items of a state: its kernel plus the closure.
    fn lr0_closure(&self, kernel: &[u32]) -> Vec<u32> {
        let mut items = kernel.to_vec();
        let mut expanded = vec![false; self.g.nonterminals.len()];
        let mut i = 0;
        while i < items.len() {
            if let Some(Sym::N(n)) = self.next_sym(items[i])
                && !expanded[n as usize]
            {
                expanded[n as usize] = true;
                for &r in &self.rules_of[n as usize] {
                    items.push(self.item(r, 0));
                }
            }
            i += 1;
        }
        items
    }

    fn build_lr0(&self) -> Vec<Lr0State> {
        let mut states: Vec<Lr0State> = Vec::new();
        let mut index: HashMap<Vec<u32>, u32> = HashMap::new();
        let initial = vec![self.item(0, 0)];
        index.insert(initial.clone(), 0);
        states.push(Lr0State { kernel: initial, transitions: BTreeMap::new() });
        let mut s = 0;
        while s < states.len() {
            let items = self.lr0_closure(&states[s].kernel);
            let mut by_symbol: BTreeMap<Sym, Vec<u32>> = BTreeMap::new();
            for &item in &items {
                if let Some(sym) = self.next_sym(item) {
                    by_symbol.entry(sym).or_default().push(item + 1);
                }
            }
            for (sym, mut kernel) in by_symbol {
                kernel.sort_unstable();
                kernel.dedup();
                let target = match index.get(&kernel) {
                    Some(&t) => t,
                    None => {
                        let t = states.len() as u32;
                        index.insert(kernel.clone(), t);
                        states.push(Lr0State { kernel, transitions: BTreeMap::new() });
                        t
                    }
                };
                states[s].transitions.insert(sym, target);
            }
            s += 1;
        }
        states
    }

    /// FIRST of the symbols after position `dot + 1` of `item`'s rule,
    /// and whether that suffix is nullable.
    fn first_of_rest(&self, item: u32) -> (Bits, bool) {
        let rule = &self.g.rules[self.item_rule[item as usize] as usize];
        let mut bits = vec![0u64; self.words];
        for sym in &rule.rhs[self.dot_of(item) + 1..] {
            match *sym {
                Sym::T(t) => {
                    set_bit(&mut bits, t as usize);
                    return (bits, false);
                }
                Sym::N(n) => {
                    union_into(&mut bits, &self.first[n as usize]);
                    if !self.nullable[n as usize] {
                        return (bits, false);
                    }
                }
            }
        }
        (bits, true)
    }

    /// LR(1) closure of items with lookahead sets.
    fn lr1_closure(&self, seed: &[(u32, Bits)]) -> Vec<(u32, Bits)> {
        let mut items: Vec<(u32, Bits)> = seed.to_vec();
        let mut position: HashMap<u32, usize> = items.iter().enumerate().map(|(i, (item, _))| (*item, i)).collect();
        let mut work: Vec<usize> = (0..items.len()).collect();
        while let Some(i) = work.pop() {
            let (item, lookahead) = (items[i].0, items[i].1.clone());
            let Some(Sym::N(n)) = self.next_sym(item) else { continue };
            let (mut la, nullable) = self.first_of_rest(item);
            if nullable {
                union_into(&mut la, &lookahead);
            }
            for &r in &self.rules_of[n as usize] {
                let target = self.item(r, 0);
                match position.get(&target) {
                    Some(&j) => {
                        if union_into(&mut items[j].1, &la) {
                            work.push(j);
                        }
                    }
                    None => {
                        position.insert(target, items.len());
                        items.push((target, la.clone()));
                        work.push(items.len() - 1);
                    }
                }
            }
        }
        items
    }

    fn build(&self) -> Tables {
        let g = self.g;
        let lr0 = self.build_lr0();
        let dummy = g.terminals.len();

        // Lookahead sets of kernel items, and propagation links.
        let mut lookaheads: Vec<Vec<Bits>> = lr0.iter().map(|s| vec![vec![0u64; self.words]; s.kernel.len()]).collect();
        let mut links: Vec<Vec<Vec<(u32, u32)>>> = lr0.iter().map(|s| vec![Vec::new(); s.kernel.len()]).collect();
        for (s, state) in lr0.iter().enumerate() {
            for (k, &kernel_item) in state.kernel.iter().enumerate() {
                let mut seed_bits = vec![0u64; self.words];
                set_bit(&mut seed_bits, dummy);
                for (item, la) in self.lr1_closure(&[(kernel_item, seed_bits)]) {
                    let Some(sym) = self.next_sym(item) else { continue };
                    let target_state = state.transitions[&sym];
                    let target_kernel = &lr0[target_state as usize].kernel;
                    let target_index = target_kernel.binary_search(&(item + 1)).expect("kernel item") as u32;
                    let mut spontaneous = la.clone();
                    if has_bit(&la, dummy) {
                        spontaneous[dummy / 64] &= !(1u64 << (dummy % 64));
                        links[s][k].push((target_state, target_index));
                    }
                    union_into(&mut lookaheads[target_state as usize][target_index as usize], &spontaneous);
                }
            }
        }
        let mut work: Vec<(u32, u32)> = Vec::new();
        for (s, state) in lr0.iter().enumerate() {
            for k in 0..state.kernel.len() {
                work.push((s as u32, k as u32));
            }
        }
        while let Some((s, k)) = work.pop() {
            let source = lookaheads[s as usize][k as usize].clone();
            for &(ts, tk) in &links[s as usize][k as usize] {
                if union_into(&mut lookaheads[ts as usize][tk as usize], &source) {
                    work.push((ts, tk));
                }
            }
        }

        // Actions.
        let mut conflicts = Vec::new();
        let mut states = Vec::with_capacity(lr0.len());
        for (s, state) in lr0.iter().enumerate() {
            let seed: Vec<(u32, Bits)> = state.kernel.iter().zip(&lookaheads[s]).map(|(item, la)| (*item, la.clone())).collect();
            let mut reductions: Vec<(u32, Bits)> = Vec::new();
            for (item, la) in self.lr1_closure(&seed) {
                if self.next_sym(item).is_none() {
                    reductions.push((self.item_rule[item as usize], la));
                }
            }
            reductions.sort_by_key(|(rule, _)| *rule);

            let mut row: Vec<Option<Action>> = vec![None; g.terminals.len()];
            let mut gotos = Vec::new();
            for (&sym, &target) in &state.transitions {
                match sym {
                    Sym::T(t) => row[t as usize] = Some(Action::Shift(target)),
                    Sym::N(n) => gotos.push((n, target)),
                }
            }
            // The accepting state reduces rule 0 unconditionally.
            let has_shift = row.iter().any(Option::is_some);
            // Resolve shift/reduce conflicts by precedence.
            for (rule, la) in reductions.iter_mut() {
                let rule_prec = g.rules[*rule as usize].prec.map(|t| g.prec[t as usize]).filter(|(level, _)| *level > 0);
                for t in 0..g.terminals.len() {
                    if !has_bit(la, t) || !matches!(row[t], Some(Action::Shift(_))) {
                        continue;
                    }
                    let (token_level, token_assoc) = g.prec[t];
                    let resolution = match rule_prec {
                        Some((rule_level, _)) if token_level > 0 => {
                            if token_level < rule_level {
                                Some(true)
                            } else if token_level > rule_level {
                                Some(false)
                            } else {
                                match token_assoc {
                                    Assoc::Left => Some(true),
                                    Assoc::Right => Some(false),
                                    Assoc::NonAssoc => {
                                        row[t] = Some(Action::Error);
                                        la[t / 64] &= !(1u64 << (t % 64));
                                        continue;
                                    }
                                    Assoc::Precedence => None,
                                }
                            }
                        }
                        _ => None,
                    };
                    match resolution {
                        // Reduce: drop the shift.
                        Some(true) => row[t] = None,
                        // Shift: drop the token from the lookahead set.
                        Some(false) => la[t / 64] &= !(1u64 << (t % 64)),
                        None => {
                            conflicts.push(format!(
                                "state {s}: shift/reduce conflict on {} with rule {rule} ({})",
                                g.terminals[t],
                                self.describe_rule(*rule)
                            ));
                            la[t / 64] &= !(1u64 << (t % 64));
                        }
                    }
                }
            }
            // Reduce/reduce: the lowest-numbered rule wins.
            for (rule, la) in &reductions {
                for t in 0..g.terminals.len() {
                    if !has_bit(la, t) {
                        continue;
                    }
                    match row[t] {
                        None => row[t] = Some(Action::Reduce(*rule)),
                        Some(Action::Reduce(other)) => {
                            conflicts
                                .push(format!("state {s}: reduce/reduce conflict on {} between rules {other} and {rule}", g.terminals[t]));
                        }
                        Some(Action::Shift(_) | Action::Error) => {}
                    }
                }
            }

            // Default reduction, as bison chooses it.
            let consistent = reductions.len() == 1 && !has_shift && !row.contains(&Some(Action::Error));
            let no_default = matches!(row[T_ERROR as usize], Some(Action::Shift(_)));
            let mut default_reduction = None;
            if consistent {
                default_reduction = Some(reductions[0].0);
            } else if !reductions.is_empty() && !no_default {
                let mut best = (0usize, 0u32);
                for (rule, _) in &reductions {
                    let count = row.iter().filter(|a| **a == Some(Action::Reduce(*rule))).count();
                    if count > best.0 {
                        best = (count, *rule);
                    }
                }
                if best.0 > 0 {
                    default_reduction = Some(best.1);
                }
            }
            let actions: Vec<(u16, Action)> = row
                .iter()
                .enumerate()
                .filter_map(|(t, a)| match a {
                    Some(Action::Reduce(r)) if Some(*r) == default_reduction => None,
                    Some(a) => Some((t as u16, *a)),
                    None => None,
                })
                .collect();
            states.push(State { actions, default_reduction, gotos });
        }
        Tables { states, conflicts }
    }

    fn describe_rule(&self, rule: u32) -> String {
        let g = self.g;
        let r = &g.rules[rule as usize];
        let mut out = format!("{}:", g.nonterminals[r.lhs as usize]);
        for sym in &r.rhs {
            out.push(' ');
            out.push_str(match *sym {
                Sym::T(t) => &g.terminals[t as usize],
                Sym::N(n) => &g.nonterminals[n as usize],
            });
        }
        out
    }
}

/// Builds the LALR(1) tables of a grammar.
pub fn build(grammar: &Grammar) -> Tables {
    Builder::new(grammar).build()
}

fn rust_string(s: &str) -> String {
    format!("{s:?}")
}

/// Generates Rust source defining the parser tables as constants:
///
/// * `TERMINALS`, `TERMINAL_DISPLAY`, `NONTERMINALS`: symbol names;
/// * `RULES`: `(lhs nonterminal, rhs length)` per rule;
/// * `ACTIONS`: per state, sorted `(terminal, action)` pairs, where a
///   positive action shifts to state `action - 1`, a negative one reduces
///   rule `-action - 1`, and zero is an explicit error;
/// * `DEFAULT_REDUCTIONS`: per state, rule number or -1;
/// * `GOTOS`: per state, sorted `(nonterminal, state)` pairs.
pub fn generate_rust(grammar: &Grammar, tables: &Tables) -> String {
    let mut out = String::new();
    out.push_str("// Generated by lilytub-lalr from the LilyPond grammar.  Do not edit.\n\n");
    let names = |label: &str, items: &[String], out: &mut String| {
        let _ = writeln!(out, "pub static {label}: [&str; {}] = [", items.len());
        for item in items {
            let _ = writeln!(out, "    {},", rust_string(item));
        }
        out.push_str("];\n\n");
    };
    names("TERMINALS", &grammar.terminals, &mut out);
    names("TERMINAL_DISPLAY", &grammar.display, &mut out);
    names("NONTERMINALS", &grammar.nonterminals, &mut out);
    let _ = writeln!(out, "pub static RULES: [(u16, u16); {}] = [", grammar.rules.len());
    for rule in &grammar.rules {
        let _ = writeln!(out, "    ({}, {}),", rule.lhs, rule.rhs.len());
    }
    out.push_str("];\n\n");
    let _ = writeln!(out, "pub static ACTIONS: [&[(u16, i32)]; {}] = [", tables.states.len());
    for state in &tables.states {
        out.push_str("    &[");
        for (t, action) in &state.actions {
            let code = match action {
                Action::Shift(s) => *s as i32 + 1,
                Action::Reduce(r) => -(*r as i32) - 1,
                Action::Error => 0,
            };
            let _ = write!(out, "({t}, {code}), ");
        }
        out.push_str("],\n");
    }
    out.push_str("];\n\n");
    let _ = writeln!(out, "pub static DEFAULT_REDUCTIONS: [i32; {}] = [", tables.states.len());
    for state in &tables.states {
        let _ = writeln!(out, "    {},", state.default_reduction.map_or(-1, |r| r as i32));
    }
    out.push_str("];\n\n");
    let _ = writeln!(out, "pub static GOTOS: [&[(u16, u32)]; {}] = [", tables.states.len());
    for state in &tables.states {
        out.push_str("    &[");
        for (n, s) in &state.gotos {
            let _ = write!(out, "({n}, {s}), ");
        }
        out.push_str("],\n");
    }
    out.push_str("];\n\n");
    // Named constants for tokens, and a lookup table for character tokens.
    out.push_str("/// Token numbers of the named terminals.\n#[allow(dead_code)]\npub mod tok {\n");
    out.push_str("    pub const END_OF_FILE: u16 = 0;\n    pub const ERROR: u16 = 1;\n    pub const UNDEFINED: u16 = 2;\n");
    let mut chars = vec![T_UNDEF; 128];
    for (i, name) in grammar.terminals.iter().enumerate().skip(3) {
        if name.starts_with('\'') {
            let inner = unquote(name);
            let mut cs = inner.chars();
            if let (Some(c), None) = (cs.next(), cs.next())
                && c.is_ascii()
            {
                chars[c as usize] = i as u16;
            }
        } else if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            let _ = writeln!(out, "    pub const {name}: u16 = {i};");
        }
    }
    out.push_str("}\n\n");
    out.push_str("/// Token number of each ASCII character: its terminal, or `tok::UNDEFINED`.\n");
    let _ = writeln!(out, "pub static CHAR_TOKENS: [u16; 128] = {chars:?};");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the tables over a token sequence; returns the reductions made.
    fn parse(g: &Grammar, t: &Tables, input: &[&str]) -> Result<Vec<u32>, String> {
        let mut tokens: Vec<u16> = input.iter().map(|name| g.terminals.iter().position(|t| t == name).expect("terminal") as u16).collect();
        tokens.push(T_END);
        let mut stack = vec![0u32];
        let mut pos = 0;
        let mut reductions = Vec::new();
        loop {
            let state = &t.states[*stack.last().unwrap() as usize];
            let action = if state.actions.is_empty() {
                state.default_reduction.map(Action::Reduce)
            } else {
                let token = tokens[pos];
                state.actions.iter().find(|(t, _)| *t == token).map(|(_, a)| *a).or(state.default_reduction.map(Action::Reduce))
            };
            match action {
                Some(Action::Shift(s)) => {
                    stack.push(s);
                    pos += 1;
                }
                Some(Action::Reduce(0)) => return Ok(reductions),
                Some(Action::Reduce(r)) => {
                    let rule = &g.rules[r as usize];
                    stack.truncate(stack.len() - rule.rhs.len());
                    let below = &t.states[*stack.last().unwrap() as usize];
                    let target = below.gotos.iter().find(|(n, _)| *n == rule.lhs).expect("goto").1;
                    stack.push(target);
                    reductions.push(r);
                }
                Some(Action::Error) | None => return Err(format!("syntax error at token {pos}")),
            }
        }
    }

    const EXPR: &str = "
%token NUM
%left '+' '-'
%left '*' '/'
%right '^'
%nonassoc '<'
%left NEG
%start expr
1 expr: NUM
2 expr: expr '+' expr
3 expr: expr '-' expr
4 expr: expr '*' expr
5 expr: expr '/' expr
6 expr: expr '^' expr
7 expr: '-' expr %prec NEG
8 expr: '(' expr ')'
9 expr: expr '<' expr
";

    #[test]
    fn precedence_and_associativity() {
        let g = Grammar::parse(EXPR).unwrap();
        let t = build(&g);
        assert!(t.conflicts.is_empty(), "{:?}", t.conflicts);
        // 1 + 2 * 3: multiply first.
        assert_eq!(parse(&g, &t, &["NUM", "'+'", "NUM", "'*'", "NUM"]).unwrap(), vec![1, 1, 1, 4, 2]);
        // 1 - 2 - 3: left-associative.
        assert_eq!(parse(&g, &t, &["NUM", "'-'", "NUM", "'-'", "NUM"]).unwrap(), vec![1, 1, 3, 1, 3]);
        // 1 ^ 2 ^ 3: right-associative.
        assert_eq!(parse(&g, &t, &["NUM", "'^'", "NUM", "'^'", "NUM"]).unwrap(), vec![1, 1, 1, 6, 6]);
        // - 1 * 2: unary minus binds tighter.
        assert_eq!(parse(&g, &t, &["'-'", "NUM", "'*'", "NUM"]).unwrap(), vec![1, 7, 1, 4]);
        // Non-associative operators cannot be chained.
        assert!(parse(&g, &t, &["NUM", "'<'", "NUM", "'<'", "NUM"]).is_err());
        assert!(parse(&g, &t, &["NUM", "'+'"]).is_err());
        assert_eq!(parse(&g, &t, &["'('", "NUM", "')'"]).unwrap(), vec![1, 8]);
    }

    #[test]
    fn unresolved_conflicts_are_reported_and_default_to_shift() {
        let g = Grammar::parse(
            "
%token IF
%token ELSE
%token X
%start stmt
1 stmt: IF stmt
2 stmt: IF stmt ELSE stmt
3 stmt: X
",
        )
        .unwrap();
        let t = build(&g);
        assert_eq!(t.conflicts.len(), 1);
        // The else attaches to the nearest if.
        assert_eq!(parse(&g, &t, &["IF", "IF", "X", "ELSE", "X"]).unwrap(), vec![3, 3, 2, 1]);
    }

    #[test]
    fn lalr_lookaheads_with_empty_rules() {
        // Needs LALR(1) lookahead (not SLR) and nullable nonterminals.
        let g = Grammar::parse(
            "
%token A
%token B
%token C
%token D
%start s
1 s: opt A x C
2 s: opt B x D
3 opt:
4 opt: D
5 x: y
6 y:
7 y: A
",
        )
        .unwrap();
        let t = build(&g);
        assert!(t.conflicts.is_empty(), "{:?}", t.conflicts);
        assert_eq!(parse(&g, &t, &["A", "C"]).unwrap(), vec![3, 6, 5, 1]);
        assert_eq!(parse(&g, &t, &["D", "B", "A", "D"]).unwrap(), vec![4, 7, 5, 2]);
        assert!(parse(&g, &t, &["A", "D"]).is_err());
    }

    #[test]
    fn consistent_states_need_no_lookahead() {
        let g = Grammar::parse(
            "
%token A
%token B
%start s
1 s: a B
2 a: A
",
        )
        .unwrap();
        let t = build(&g);
        // After shifting A the only action is reducing rule 2.
        let after_a = t.states.iter().find(|s| s.default_reduction == Some(2)).expect("state");
        assert!(after_a.actions.is_empty());
    }
}
