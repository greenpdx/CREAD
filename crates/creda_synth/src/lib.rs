//! Verilog made into CReda's netlist by CReda itself, without Yosys: the
//! sources read by `creda_verilog`, each module elaborated for the values
//! its parameters are given (`generate` expanded, widths and signs worked
//! out, constant functions run), and its logic made into the cells of
//! Yosys's library that the simulator takes, as `read_verilog` and the
//! passes of `scripts/elab.ys` would make them: a constant X a 0, and a
//! choice of Z a tristate buffer.
//!
//! What is made means what the Verilog does, cell for cell as Yosys
//! gives it where it can be, and is checked against Yosys's netlist of
//! the same sources, by simulation and by proof.

mod cells;
mod module;

use std::collections::HashMap;
use std::rc::Rc;

use creda_core::ir::Design;
use creda_verilog::ast::{self, ItemKind};

pub use cells::Sig;

/// A source file, read.
pub(crate) struct File {
    pub read: creda_verilog::Read,
}

impl File {
    /// A problem at a place in this file, as `file:line:column: message`.
    pub fn at(&self, span: creda_verilog::Span, message: impl Into<String>) -> String {
        self.read.sources.say(&creda_verilog::Problem {
            span,
            message: message.into(),
        })
    }
}

/// Makes the netlist of Verilog sources, each a file's name and text:
/// the top is the module given, or the one no other places.
pub fn synthesize(files: &[(String, String)], top: Option<&str>) -> Result<Design, Vec<String>> {
    let mut problems = Vec::new();
    let mut read = Vec::new();
    for (name, text) in files {
        let file = creda_verilog::read(name, text, &|_| None, &[]);
        problems.extend(file.said());
        read.push(Rc::new(File { read: file }));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut modules: HashMap<String, (Rc<File>, Rc<ast::Module>)> = HashMap::new();
    let mut order = Vec::new();
    for file in &read {
        for item in &file.read.source.items {
            if let ItemKind::Module(module) = &item.kind {
                if modules.contains_key(&module.name) {
                    problems
                        .push(file.at(item.span, format!("`{}` is a module twice", module.name)));
                    continue;
                }
                order.push(module.name.clone());
                modules.insert(module.name.clone(), (file.clone(), Rc::new(module.clone())));
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let top = match top {
        Some(name) => {
            if !modules.contains_key(name) {
                return Err(vec![format!("there is no module `{name}`")]);
            }
            name.to_owned()
        }
        None => {
            let placed: Vec<String> = modules
                .values()
                .flat_map(|(_, module)| module::placed_names(module))
                .collect();
            let tops: Vec<&String> = order.iter().filter(|name| !placed.contains(name)).collect();
            match tops.as_slice() {
                [one] => (*one).clone(),
                [] => {
                    return Err(vec![
                        "every module is placed by another: which is the top?".into(),
                    ]);
                }
                many => {
                    let names: Vec<&str> = many.iter().map(|name| name.as_str()).collect();
                    return Err(vec![format!("which is the top: {}?", names.join(", "))]);
                }
            }
        }
    };
    let mut synth = module::Synth::new(modules);
    let name = synth
        .specialize(&top, &[])
        .map_err(|problem| vec![problem])?;
    let modules = synth.finish();
    let top = modules
        .iter()
        .position(|module| module.name == name)
        .expect("made");
    Ok(Design { modules, top })
}
