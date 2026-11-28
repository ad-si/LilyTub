//! lily/kievan-ligature-engraver.cc

use std::any::Any;

use lilypot_scheme::{R, Value, sym};

use crate::context::Context;
use crate::engraver::{GrobInfo, lookup_acknowledger, make_spanner, non_null};
use crate::engraver_acknowledgers;
use crate::engravers::coherent_ligature_engraver::{CoherentLigatureEngraver, CoherentLigatureEngraverImpl, move_related_items_to_column};
use crate::engravers::ligature_engraver::LigatureEngraverImpl;
use crate::geometry::{Axis, Direction, START};
use crate::grob::{Grob, Item, Spanner};
use crate::layout::rhythmic_head;
use crate::misc::{contract, contract_sub_mul};
use crate::prob::Prob;
use crate::stencil::as_stencil;
use crate::translator::{Translator, TranslatorImpl, add_translator};
use crate::translator_listeners;

pub struct KievanLigatureEngraver {
    coherent: CoherentLigatureEngraver,
}

impl KievanLigatureEngraver {
    fn create(_context: &'static Context) -> R<Box<dyn TranslatorImpl>> {
        Ok(Box::new(KievanLigatureEngraver { coherent: CoherentLigatureEngraver::new() }))
    }

    fn listen_ligature(&self, _tr: &'static Translator, ev: &'static Prob) -> R<()> {
        self.coherent.base.listen_ligature(ev);
        Ok(())
    }

    fn acknowledge_rest(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.coherent.base.acknowledge_rest(tr, info)
    }

    fn acknowledge_ligature_head(&self, tr: &'static Translator, info: GrobInfo) -> R<()> {
        self.coherent.base.acknowledge_ligature_head(tr, info)
    }

    /// Returns the minimum length of the ligature.
    fn fold_up_primitives(&self, primitives: &[Item], mut padding: f64) -> R<f64> {
        const FUNCTION: &str = "Kievan_ligature_engraver::fold_up_primitives";
        let mut first: Option<Item> = None;
        let mut accumul_acc_space = 0.0;
        // Start off with some padding on the left.
        let mut min_length = padding;

        for (i, &current) in primitives.iter().enumerate() {
            let my_ext = current.extent(Some(current.grob()), Axis::X)?;
            let mut head_width = my_ext.length();
            if i == 0 {
                first = Some(current);
            }

            // Accidentals are part of the spacing problem.
            let acc_gr = Grob::unsmob(current.get_object(sym!("accidental-grob"))?);
            if let Some(acc_gr) = acc_gr
                && i > 0
            {
                let acc_ext = acc_gr.extent(Some(acc_gr), Axis::X)?;
                accumul_acc_space += acc_ext.length();
            }

            move_related_items_to_column(current, first.expect("set in the first round").get_column(), min_length)?;

            // Check if we have any dots.
            if rhythmic_head::dot_count(current.grob())? != 0 {
                let dot_gr = non_null(rhythmic_head::get_dots(current.grob())?, FUNCTION, "the dots of a dotted head")?;

                // Upstream: this is ugly and should probably be handled by
                // configuring the DotColumn appropriately.  These dots are
                // disconnected from their dot column, see
                // move_related_items_to_column.  This also means the
                // padding isn't configurable as DotColumn.padding is.
                let stil = as_stencil(dot_gr.get_property(sym!("dot-stencil"))?);
                let dot_width = stil.map_or(0.0, |stil| stil.extent(Axis::X).length());
                head_width += contract_sub_mul(dot_width, 0.5, padding - accumul_acc_space);
                dot_gr.translate_axis(contract(0.5, padding - accumul_acc_space, dot_width), Axis::X);
            }

            // Add more padding if an accidental is coming up.
            if i + 1 < primitives.len() {
                let next = primitives[i + 1];
                if let Some(acc_gr) = Grob::unsmob(next.get_object(sym!("accidental-grob"))?) {
                    let acc_ext = acc_gr.extent(Some(acc_gr), Axis::X)?;
                    padding += acc_ext.length();
                }
            }

            min_length += head_width + padding - accumul_acc_space;
        }
        Ok(min_length)
    }
}

impl LigatureEngraverImpl for KievanLigatureEngraver {
    fn create_ligature_spanner(&self, tr: &'static Translator) -> R<Spanner> {
        make_spanner(tr, "KievanLigature", Value::NIL)
    }

    fn typeset_ligature(&self, tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        self.coherent.typeset_ligature(tr, self, ligature, primitives)
    }
}

impl CoherentLigatureEngraverImpl for KievanLigatureEngraver {
    fn build_ligature(&self, _tr: &'static Translator, ligature: Spanner, primitives: &[Item]) -> R<()> {
        let padding = ligature.get_property_real(sym!("padding"), 0.0)?;
        let min_length = self.fold_up_primitives(primitives, padding)?;
        if ligature.get_property_real(sym!("minimum-length"), 0.0)? < min_length {
            ligature.set_property(sym!("minimum-length"), Value::real(min_length))?;
        }
        Ok(())
    }
}

fn listeners() -> Value {
    translator_listeners!(KievanLigatureEngraver, "Kievan_ligature_engraver";
        "ligature" => listen_ligature,
    )
}

impl TranslatorImpl for KievanLigatureEngraver {
    fn class_name(&self) -> &'static str {
        "Kievan_ligature_engraver"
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
        if start_end != START {
            return Value::UNDEFINED;
        }
        let table = engraver_acknowledgers!(KievanLigatureEngraver, "Kievan_ligature_engraver";
            "rest" => acknowledge_rest,
            "ligature_head" => acknowledge_ligature_head,
        );
        lookup_acknowledger(table, sym)
    }

    fn pre_process_music(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.pre_process_music(tr)
    }

    fn process_music(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.process_music(tr, self)
    }

    fn stop_translation_timestep(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.stop_translation_timestep(tr, self)
    }

    fn finalize(&self, tr: &'static Translator) -> R<()> {
        self.coherent.base.finalize(tr, self)
    }
}

pub(crate) fn init() {
    add_translator("Kievan_ligature_engraver", listeners(), KievanLigatureEngraver::create);
}
