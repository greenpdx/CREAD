//! The hierarchical netlist IR.
//!
//! A design is a set of modules. A module owns a pool of single-bit wires,
//! numbered from zero, and everything in it (ports, named nets, instance
//! connections) is a list of references to those wires or to constants.
//! This is the form a Yosys netlist arrives in, and the form a schematic
//! lowers to; [`crate::elab`] turns it into the word level netlist the
//! simulator runs.

use std::collections::BTreeMap;

use crate::value::{Bit, Value};

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Dir {
    In,
    Out,
    InOut,
}

/// One bit of a connection: a wire of the enclosing module, or a constant.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum BitRef {
    Wire(u32),
    Const(Bit),
}

/// A cell or module parameter.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Param {
    Bits(Value),
    Str(String),
}

#[derive(Clone, Debug)]
pub struct Port {
    pub name: String,
    pub dir: Dir,
    /// Least significant bit first.
    pub bits: Vec<BitRef>,
}

/// A name for a group of bits. Several nets may name the same wires.
#[derive(Clone, Debug)]
pub struct Net {
    pub name: String,
    /// Least significant bit first.
    pub bits: Vec<BitRef>,
    /// False for names the tool that wrote the netlist invented.
    pub public: bool,
    /// Power-up value, if the design gives one.
    pub init: Option<Value>,
    /// Source location, such as `alu.v:12.3-12.9`.
    pub src: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Conn {
    pub port: String,
    /// Known for primitive cells. For instances of modules it is taken from
    /// the module's own ports.
    pub dir: Option<Dir>,
    /// Least significant bit first.
    pub bits: Vec<BitRef>,
}

/// An instance of a primitive cell or of another module.
#[derive(Clone, Debug)]
pub struct Instance {
    pub name: String,
    /// A primitive cell type such as `$add`, or the name of a module.
    pub kind: String,
    pub public: bool,
    pub params: BTreeMap<String, Param>,
    pub conns: Vec<Conn>,
    pub src: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    pub name: String,
    /// Wires are numbered `0..wire_count`.
    pub wire_count: u32,
    pub ports: Vec<Port>,
    pub nets: Vec<Net>,
    pub instances: Vec<Instance>,
}

#[derive(Clone, Debug)]
pub struct Design {
    pub modules: Vec<Module>,
    /// Index of the top module in `modules`.
    pub top: usize,
}

impl Design {
    pub fn top(&self) -> &Module {
        &self.modules[self.top]
    }

    pub fn module(&self, name: &str) -> Option<&Module> {
        self.modules.iter().find(|module| module.name == name)
    }
}
