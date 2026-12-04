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
//! declared, inputs on the left and the rest on the right, unless the
//! block designer put them otherwise: then the netlist's `creda` note
//! lists them in the order shown, each with its side. It cannot be gone
//! into, and its parameters were fixed when it was imported.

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
    /// The pins in the order shown, each with its side, if they were
    /// put so.
    #[serde(default)]
    pins: Vec<Placed>,
}

#[derive(Deserialize)]
struct Placed {
    name: String,
    side: String,
}

/// The ports in the order `pins` puts them, on the sides it gives; any
/// it does not name after them, as their direction puts them.
fn placed(mut ports: Vec<Port>, pins: &[Placed]) -> Vec<Port> {
    let mut shown = Vec::with_capacity(ports.len());
    for pin in pins {
        if let Some(at) = ports.iter().position(|port| port.name == pin.name) {
            let mut port = ports.remove(at);
            port.side = match pin.side.as_str() {
                "left" => Side::Left,
                "right" => Side::Right,
                _ => Side::Auto,
            };
            shown.push(port);
        }
    }
    shown.extend(ports);
    shown
}

/// The end of the JSON string that starts at `at`: just past its quote.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut at = at + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// Where the value of the top object's key `creda` is in a netlist's
/// text, if it has one and it is an object.
fn note_span(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut at = text.find('{')? + 1;
    let (mut depth, mut key) = (1usize, true);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                let end = string_end(bytes, at)?;
                if depth == 1 && key {
                    let name = &text[at + 1..end - 1];
                    let mut value = end;
                    while bytes.get(value)?.is_ascii_whitespace() || bytes[value] == b':' {
                        value += 1;
                    }
                    if name == "creda" {
                        if bytes[value] != b'{' {
                            return None;
                        }
                        let mut close = value;
                        let mut inner = 0usize;
                        while close < bytes.len() {
                            match bytes[close] {
                                b'"' => {
                                    close = string_end(bytes, close)?;
                                    continue;
                                }
                                b'{' | b'[' => inner += 1,
                                b'}' | b']' => {
                                    inner -= 1;
                                    if inner == 0 {
                                        return Some((value, close + 1));
                                    }
                                }
                                _ => {}
                            }
                            close += 1;
                        }
                        return None;
                    }
                    key = false;
                    at = value;
                    continue;
                }
                at = end;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b',' if depth == 1 => key = true,
            _ => {}
        }
        at += 1;
    }
    None
}

/// A Verilog block's netlist with its pins put as `pins` says: each
/// named, in the order shown, with its side. Only the `creda` note
/// changes; the rest of the text stays as it was.
pub fn arrange(netlist: &str, pins: &[(String, Side)]) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_str(netlist).map_err(|error| error.to_string())?;
    let mut note = value
        .get("creda")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let placed: Vec<serde_json::Value> = pins
        .iter()
        .map(|(name, side)| {
            let side = match side {
                Side::Left => "left",
                Side::Right => "right",
                Side::Auto => "auto",
            };
            serde_json::json!({"name": name, "side": side})
        })
        .collect();
    note["pins"] = serde_json::Value::Array(placed);
    let text = serde_json::to_string_pretty(&note)
        .expect("JSON")
        .replace('\n', "\n  ");
    Ok(match note_span(netlist) {
        Some((start, end)) => format!("{}{text}{}", &netlist[..start], &netlist[end..]),
        None => {
            let open = netlist
                .find('{')
                .ok_or("the netlist is not a JSON object")?
                + 1;
            format!(
                "{}\n  \"creda\": {text},{}",
                &netlist[..open],
                &netlist[open..]
            )
        }
    })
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
    let declared = top.ports.iter().enumerate().map(|(number, port)| Port {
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
        note: String::new(),
        start: None,
    });
    let pins = root
        .creda
        .as_ref()
        .map(|note| note.pins.as_slice())
        .unwrap_or(&[]);
    Ok(Module {
        name: name.to_owned(),
        note: format!("imported from Verilog: the module `{}`", top.name),
        ports: placed(declared.collect(), pins),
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
