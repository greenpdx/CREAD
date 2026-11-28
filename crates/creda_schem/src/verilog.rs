//! Verilog blocks: a module of a project that was imported from
//! Verilog, and is a netlist where another module is a drawing.
//!
//! A project keeps two files for one: the Verilog as it was given, and
//! the netlist Yosys made of it, as JSON. Nothing here runs Yosys; the
//! netlist is read, and the Verilog is only kept, and checked to be the
//! Verilog the netlist was made from.
//!
//! On a sheet a Verilog block is a part like any module: its pins are
//! the ports of the Verilog's top module, in the order they are
//! declared. It cannot be gone into, and its parameters were fixed when
//! it was imported.

use std::sync::Arc;

use creda_core::ir::{self, Design};
use creda_hdl::yosys_json;
use serde::Deserialize;

use crate::expr::Expr;
use crate::model::{Dir, Module, Port, Side};

/// What a module that was imported from Verilog holds in place of a
/// drawing.
#[derive(Clone, Debug)]
pub struct Imported {
    /// The Verilog it was made from, as it was given.
    pub source: String,
    /// The netlist Yosys made of it, as its file has it.
    pub netlist: String,
    /// That netlist, read.
    pub design: Arc<Design>,
    /// What the netlist says it was made from: see [`mark`].
    pub made_from: Option<String>,
}

/// Two are the same if their files are: the rest follows from those.
impl PartialEq for Imported {
    fn eq(&self, other: &Imported) -> bool {
        self.source == other.source && self.netlist == other.netlist
    }
}

impl Eq for Imported {}

/// What stands for a text in a netlist made from it, so that a change
/// to the text is noticed: its FNV-1a hash, in 64 bits.
pub fn mark(source: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}")
}

/// What `creda import` adds to the netlist Yosys writes, under the key
/// `creda` beside Yosys's own.
#[derive(Deserialize)]
struct Root {
    #[serde(default)]
    creda: Option<Note>,
}

#[derive(Deserialize)]
struct Note {
    source: String,
}

impl Imported {
    /// True if the Verilog kept is not the Verilog the netlist was made
    /// from: it was changed, and has to be imported again.
    pub fn stale(&self) -> bool {
        self.made_from.as_deref() != Some(mark(&self.source).as_str())
    }
}

/// Reads a Verilog block from the text of its two files, as the module
/// `name` of a project.
pub fn read(name: &str, source: &str, netlist: &str) -> Result<Module, String> {
    let design = yosys_json::read(netlist, None).map_err(|error| error.to_string())?;
    let root: Root = serde_json::from_str(netlist).map_err(|error| error.to_string())?;
    let top = &design.modules[design.top];
    let ports = top.ports.iter().enumerate().map(|(number, port)| Port {
        // A port's ID is for the drawing it is placed in to hold it by.
        // The Verilog's own name may not be a fit one, so they are
        // numbered, in the order declared.
        id: format!("p_{number}"),
        name: port.name.clone(),
        dir: match port.dir {
            ir::Dir::In => Dir::In,
            ir::Dir::Out => Dir::Out,
            ir::Dir::InOut => Dir::InOut,
        },
        width: Expr::Int(port.bits.len() as u64),
        side: Side::Auto,
        show: Default::default(),
    });
    Ok(Module {
        name: name.to_owned(),
        note: format!("imported from Verilog: the module `{}`", top.name),
        ports: ports.collect(),
        verilog: Some(Imported {
            source: source.to_owned(),
            netlist: netlist.to_owned(),
            design: Arc::new(design),
            made_from: root.creda.map(|note| note.source),
        }),
        ..Module::default()
    })
}

/// The modules of a Verilog block's netlist as modules of a design it
/// is part of: each named under the block's name, so that two blocks
/// may each have a module called the same; and the name of the top of
/// them.
pub fn modules(name: &str, imported: &Imported) -> (Vec<ir::Module>, String) {
    let design = &imported.design;
    let own: Vec<&str> = design
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    let under = |module: &str| format!("{name}/{module}");
    let renamed = design.modules.iter().map(|module| {
        let mut module = module.clone();
        module.name = under(&module.name);
        for instance in &mut module.instances {
            if own.contains(&instance.kind.as_str()) {
                instance.kind = under(&instance.kind);
            }
        }
        module
    });
    (renamed.collect(), under(&design.modules[design.top].name))
}
