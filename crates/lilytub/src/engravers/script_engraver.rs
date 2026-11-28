//! lily/script-engraver.cc

use std::any::Any;
use std::cell::RefCell;

use lilytub_scheme::prims::control::object_property;
use lilytub_scheme::{R, Value, apply, error, number, sym, write_string};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_item};
use crate::general::assq;
use crate::geometry::{CENTER, Direction, START};
use crate::grob::Grob;
use crate::layout::side_position_interface;
use crate::prob::Prob;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::{engraver_acknowledgers, translator_listeners};

#[derive(Clone, Copy)]
struct ScriptTuple {
    event: &'static Prob,
    script: Option<&'static Grob>,
}

pub struct ScriptEngraver {
    scripts: RefCell<Vec<ScriptTuple>>,
}

/// Adds the properties, one by one for each Script.  A little memory could
/// be saved by tacking the props onto the Script grob (i.e. make
/// ScriptStaccato, ScriptMarcato, etc.).
pub fn make_script_from_event(p: &'static Grob, tg: &'static Context, art_type: Value, index: usize) -> R<()> {
    // Breathing_sign has similar (but simpler) code.  A change here might
    // warrant a change there.
    if !art_type.is_symbol() {
        p.programming_error(&format!("articulation-type must be a symbol since 2.23.6: {}", write_string(art_type)));
    }

    let alist = tg.get_property(sym!("scriptDefinitions"));
    let Some(art) = assq(art_type, alist) else {
        p.warning(&format!("do not know how to interpret articulation: {}", write_string(art_type)));
        return Ok(());
    };

    let mut art = art.cdr()?;

    let mut priority_found = false;

    while let Some(cell) = art.as_pair() {
        art = cell.cdr();
        let prop_pair = cell.car();
        let sym = prop_pair.car()?;
        let type_ = object_property(sym, sym!("backend-type?"));
        if !type_.is_procedure() {
            p.programming_error(&format!("invalid grob property name in script definition: {}", write_string(sym)));
            continue;
        }

        let mut val = prop_pair.cdr()?;

        if sym == sym!("script-priority") {
            priority_found = true;
            // Make sure they're in order of user input by adding index i.
            // Don't use the direction in this priority.  Smaller means
            // closer to the head.
            val = number::add(val, Value::int(index as i64))?;
        }

        let preset = p.get_property_data(sym);
        if val.is_nil() || apply(type_, &[preset])?.is_false() {
            p.set_property(sym, val)?;
        }
    }

    if !priority_found {
        p.set_property(sym!("script-priority"), Value::int(index as i64))?;
    }
    Ok(())
}

impl ScriptEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(ScriptEngraver { scripts: RefCell::new(Vec::new()) }))
    }

    fn listen_articulation(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        // Discard double articulations for part-combining.
        let art_type = ev.get_property(sym!("articulation-type"));
        if self.scripts.borrow().iter().any(|t| t.event.get_property(sym!("articulation-type")) == art_type) {
            return Ok(());
        }

        self.scripts.borrow_mut().push(ScriptTuple { event: ev, script: None });
        Ok(())
    }

    /// The script grobs.  Upstream uses them without checking that
    /// process_music has made them.
    fn script_grobs(&self) -> R<Vec<&'static Grob>> {
        let mut grobs = Vec::new();
        for t in self.scripts.borrow().iter() {
            match t.script {
                Some(script) => grobs.push(script),
                None => return error::misc("Script_engraver", "articulation event without script grob", &[]),
            }
        }
        Ok(grobs)
    }

    fn add_support_to_all(&self, info: GrobInfo) -> R<()> {
        for e in self.script_grobs()? {
            side_position_interface::add_support(e, info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_stem(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        for e in self.script_grobs()? {
            if Direction::from_value(e.get_property(sym!("side-relative-direction"))?) != CENTER {
                e.set_object(sym!("direction-source"), info.grob().self_scm());
            }

            side_position_interface::add_support(e, info.grob())?;
        }
        Ok(())
    }

    fn acknowledge_stem_tremolo(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support_to_all(info)
    }

    fn acknowledge_tie(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support_to_all(info)
    }

    fn acknowledge_end_tie(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support_to_all(info)
    }

    fn acknowledge_inline_accidental(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.add_support_to_all(info)
    }

    fn acknowledge_rhythmic_head(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        if info.event_cause()?.is_some() {
            for e in self.script_grobs()? {
                if side_position_interface::is_on_x_axis(e)? && e.get_y_parent().is_none() {
                    e.set_y_parent(Some(info.grob()));
                }

                side_position_interface::add_support(e, info.grob())?;
            }
        }
        Ok(())
    }

    fn acknowledge_note_column(&self, _tr: &'static Translator, info: GrobInfo) -> R<()> {
        let note_column = info.item_arg()?;
        // Make note column the parent of the script.  That is not correct,
        // but due to seconds in a chord, noteheads may be swapped around
        // horizontally.
        //
        // As the note head to put it on is not known now, postpone this
        // decision to Script_interface::calc_direction ().
        for e in self.script_grobs()? {
            if e.get_x_parent().is_none() && side_position_interface::is_on_y_axis(e)? {
                e.set_x_parent(Some(note_column.grob()));
            }
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(ScriptEngraver, "Script_engraver";
        "articulation" => listen_articulation,
    )
}

impl TranslatorImpl for ScriptEngraver {
    fn class_name(&self) -> &'static str {
        "Script_engraver"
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
        let table = if start_end == START {
            engraver_acknowledgers!(ScriptEngraver, "Script_engraver";
                "rhythmic_head" => acknowledge_rhythmic_head,
                "stem" => acknowledge_stem,
                "tie" => acknowledge_tie,
                "note_column" => acknowledge_note_column,
                "stem_tremolo" => acknowledge_stem_tremolo,
                "inline_accidental" => acknowledge_inline_accidental,
            )
        } else {
            engraver_acknowledgers!(ScriptEngraver, "Script_engraver";
                "tie" => acknowledge_end_tie,
            )
        };
        lookup_acknowledger(table, sym)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        let count = self.scripts.borrow().len();
        for i in 0..count {
            let ev = self.scripts.borrow()[i].event;

            let p = make_item(tr, "Script", ev.value())?.grob();

            make_script_from_event(p, tr.context(), ev.get_property(sym!("articulation-type")), i)?;

            self.scripts.borrow_mut()[i].script = Some(p);

            let force_dir = ev.get_property(sym!("direction"));
            if Direction::is_scm(force_dir) && Direction::from_value(force_dir) != CENTER {
                p.set_property(sym!("direction"), force_dir)?;
            }
        }
        Ok(())
    }

    fn stop_translation_timestep(&self, _tr: &'static Translator) -> R<()> {
        self.scripts.borrow_mut().clear();
        Ok(())
    }
}

pub(crate) fn init() {
    add_translator("Script_engraver", listeners(), ScriptEngraver::create);
}
