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
    synthesize_reading(files, top, &|_| None)
}

/// As [`synthesize`], with the files the design reads itself
/// (`$readmemh`) given by `read`, by the name the design gives.
pub fn synthesize_reading(
    files: &[(String, String)],
    top: Option<&str>,
    reader: &dyn Fn(&str) -> Option<String>,
) -> Result<Design, Vec<String>> {
    synthesize_with(files, top, &[], reader)
}

/// As [`synthesize_reading`], the top module's parameters given values,
/// each a name and a Verilog number (`8`, `4'b1010`, `-3`).
pub fn synthesize_with(
    files: &[(String, String)],
    top: Option<&str>,
    params: &[(String, String)],
    reader: &dyn Fn(&str) -> Option<String>,
) -> Result<Design, Vec<String>> {
    let mut given = Vec::new();
    for (name, text) in params {
        let (negative, digits) = match text.trim().strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.trim()),
        };
        let Some((value, signed)) = creda_core::ops::number(digits) else {
            return Err(vec![format!(
                "`{name}={text}`: `{text}` is not a Verilog number"
            )]);
        };
        let value = if negative {
            creda_core::ops::neg(&value)
        } else {
            value
        };
        given.push((Some(name.clone()), value, signed || negative));
    }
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
    let mut synth = module::Synth::new(modules, reader);
    let mut name = synth
        .specialize(&top, &given)
        .map_err(|problem| vec![problem])?;
    let mut modules = synth.finish();
    // The top keeps its own name, given values or not, as Yosys's
    // `chparam` leaves it, if no other module has it.
    if name != top && !modules.iter().any(|module| module.name == top) {
        for module in &mut modules {
            if module.name == name {
                module.name = top.clone();
            }
        }
        name = top.clone();
    }
    let top = modules
        .iter()
        .position(|module| module.name == name)
        .expect("made");
    Ok(Design { modules, top })
}
