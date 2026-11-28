//! lily/system-start-delimiter-engraver.cc

use std::any::Any;
use std::cell::{Cell, RefCell};

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner_sym, property_grob};
use crate::engraver_acknowledgers;
use crate::geometry::{Direction, LEFT, RIGHT, START};
use crate::grob::{Grob, Spanner, pointer_group_interface};
use crate::layout::side_position_interface;
use crate::translator::{Translator, TranslatorImpl, add_translator};

/// `Bracket_nesting_node` with its two subclasses.
enum BracketNestingNode {
    Group(BracketNestingGroup),
    /// `Bracket_nesting_staff`: a place for one staff, taken or not.
    Staff(Cell<Option<&'static Grob>>),
}

struct BracketNestingGroup {
    delimiter: Cell<Option<Spanner>>,
    children: RefCell<Vec<BracketNestingNode>>,
    symbol: Cell<Value>,
}

impl BracketNestingNode {
    fn add_staff(&self, g: &'static Grob) -> R<bool> {
        match self {
            BracketNestingNode::Group(group) => group.add_staff(g),
            BracketNestingNode::Staff(staff) => {
                if staff.get().is_none() {
                    staff.set(Some(g));
                    return Ok(true);
                }
                Ok(false)
            }
        }
    }

    fn add_support(&self, g: &'static Grob) -> R<()> {
        match self {
            BracketNestingNode::Group(group) => group.add_support(g),
            BracketNestingNode::Staff(_) => Ok(()),
        }
    }

    fn set_bound(&self, d: Direction, g: &'static Grob) -> R<()> {
        match self {
            BracketNestingNode::Group(group) => group.set_bound(d, g),
            BracketNestingNode::Staff(_) => Ok(()),
        }
    }

    fn set_nesting_support(&self, parent: Option<&'static Grob>) -> R<()> {
        match self {
            BracketNestingNode::Group(group) => group.set_nesting_support(parent),
            BracketNestingNode::Staff(_) => Ok(()),
        }
    }

    fn create_grobs(&self, tr: &'static Translator, default_type: Value) -> R<()> {
        match self {
            BracketNestingNode::Group(group) => group.create_grobs(tr, default_type),
            BracketNestingNode::Staff(_) => Ok(()),
        }
    }
}

impl BracketNestingGroup {
    fn new() -> BracketNestingGroup {
        BracketNestingGroup { delimiter: Cell::new(None), children: RefCell::new(Vec::new()), symbol: Cell::new(Value::NIL) }
    }

    /// The delimiter; `create_grobs` runs right after `fill_from_list`.
    fn delimiter(&self) -> Spanner {
        self.delimiter.get().expect("Bracket_nesting_group: the delimiter is created before it is used")
    }

    fn create_grobs(&self, tr: &'static Translator, default_type: Value) -> R<()> {
        let symbol = self.symbol.get();
        let type_ = if symbol.is_symbol() { symbol } else { default_type };
        // `ly_symbol2string`.
        if !type_.is_symbol() {
            return lilypot_scheme::error::wrong_type("symbol->string", 1, type_);
        }
        self.delimiter.set(Some(make_spanner_sym(tr, type_, Value::NIL)?));

        for child in self.children.borrow().iter() {
            child.create_grobs(tr, default_type)?;
        }
        Ok(())
    }

    fn add_support(&self, g: &'static Grob) -> R<()> {
        side_position_interface::add_support(g, self.delimiter().grob())?;
        for child in self.children.borrow().iter() {
            child.add_support(g)?;
        }
        Ok(())
    }

    fn set_bound(&self, d: Direction, g: &'static Grob) -> R<()> {
        self.delimiter().set_bound(d, g)?;
        for child in self.children.borrow().iter() {
            child.set_bound(d, g)?;
        }
        Ok(())
    }

    fn set_nesting_support(&self, parent: Option<&'static Grob>) -> R<()> {
        if let Some(parent) = parent {
            side_position_interface::add_support(self.delimiter().grob(), parent)?;
        }

        for child in self.children.borrow().iter() {
            child.set_nesting_support(Some(self.delimiter().grob()))?;
        }
        Ok(())
    }

    /// `Bracket_nesting_group::from_list`.
    fn fill_from_list(&self, x: Value) {
        for entry in x.iter() {
            if entry.is_pair() {
                let node = BracketNestingGroup::new();
                node.fill_from_list(entry);
                self.children.borrow_mut().push(BracketNestingNode::Group(node));
            } else if entry == sym!("SystemStartBrace")
                || entry == sym!("SystemStartBracket")
                || entry == sym!("SystemStartBar")
                || entry == sym!("SystemStartSquare")
            {
                self.symbol.set(entry);
            } else {
                self.children.borrow_mut().push(BracketNestingNode::Staff(Cell::new(None)));
            }
        }
    }

    fn add_staff(&self, grob: &'static Grob) -> R<bool> {
        for child in self.children.borrow().iter() {
            if child.add_staff(grob)? {
                pointer_group_interface::add_grob(self.delimiter().grob(), sym!("elements"), grob)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub struct SystemStartDelimiterEngraver {
    nesting: RefCell<Option<BracketNestingGroup>>,
}

/// The error for an acknowledgement before the first `process_music`:
/// upstream uses the null `nesting_` unchecked.
fn no_nesting<T>() -> R<T> {
    lilypot_scheme::error::misc(
        "System_start_delimiter_engraver",
        "grob acknowledged before the delimiters were created: GNU LilyPond dereferences a null pointer",
        &[],
    )
}

impl SystemStartDelimiterEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(SystemStartDelimiterEngraver { nesting: RefCell::new(None) }))
    }

    fn acknowledge_staff_symbol(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        let staff = inf.spanner_arg()?.grob();
        let nesting = self.nesting.borrow();
        let Some(nesting) = nesting.as_ref() else { return no_nesting() };
        let succ = nesting.add_staff(staff)?;
        if !succ {
            nesting.children.borrow_mut().push(BracketNestingNode::Staff(Cell::new(None)));
            nesting.add_staff(staff)?;
        }
        Ok(())
    }

    fn acknowledge_system_start_delimiter(&self, _tr: &'static Translator, inf: GrobInfo) -> R<()> {
        let nesting = self.nesting.borrow();
        let Some(nesting) = nesting.as_ref() else { return no_nesting() };
        nesting.add_support(inf.grob())
    }
}

impl TranslatorImpl for SystemStartDelimiterEngraver {
    fn class_name(&self) -> &'static str {
        "System_start_delimiter_engraver"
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
    fn get_acknowledger(&self, sym: Value, start_end: Direction) -> Value {
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(SystemStartDelimiterEngraver, "System_start_delimiter_engraver";
            "staff_symbol" => acknowledge_staff_symbol,
            "system_start_delimiter" => acknowledge_system_start_delimiter,
        );
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        if self.nesting.borrow().is_none() {
            *self.nesting.borrow_mut() = Some(BracketNestingGroup::new());
            let nesting = self.nesting.borrow();
            let nesting = nesting.as_ref().expect("nesting was just set");
            let hierarchy = tr.get_property(sym!("systemStartDelimiterHierarchy"));
            let delimiter_name = tr.get_property(sym!("systemStartDelimiter"));

            nesting.fill_from_list(hierarchy);
            nesting.create_grobs(tr, delimiter_name)?;
            nesting.set_bound(LEFT, property_grob(tr, sym!("currentCommandColumn"))?)?;
        }
        Ok(())
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        let nesting = self.nesting.borrow();
        if let Some(nesting) = nesting.as_ref() {
            nesting.set_bound(RIGHT, property_grob(tr, sym!("currentCommandColumn"))?)?;
            nesting.set_nesting_support(None)?;
        }
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("System_start_delimiter_engraver", Value::NIL, SystemStartDelimiterEngraver::create);
}
