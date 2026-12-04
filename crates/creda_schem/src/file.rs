//! The text files a project is kept in.
//!
//! ```text
//! myproj/
//!   creda.toml             the project: name, top module, format version
//!   modules/counter.ron    one file per module
//! ```
//!
//! A module file is RON. Reading uses the `ron` crate. Writing is done
//! here, because the files are meant to be diffed and merged like source
//! code: there is **one record per line**, a port, an instance, a net, a
//! place or a wire, so changing one thing changes one line, and records
//! are **in a fixed order**, so the same module always gives the same
//! bytes.
//!
//! Comments in a file are not kept: a save rewrites the whole file. A
//! `note` on a module, instance or net is kept. [`has_comments`] tells
//! the editor when to warn.

use std::fmt::Write as _;

use serde::Deserialize;
use serde::de::{self, Deserializer, Visitor};

use crate::expr::Expr;
use std::collections::BTreeMap;

use crate::model::{Dir, Id, Module, Project, Radix, Show, Side};

/// The version of the file format this code writes. A project written by
/// a later version says so in `creda.toml`.
pub const FORMAT: u32 = 7;

/// The format a project is written in: the lowest that holds what it
/// has, so that a project without what a later format added is still
/// read by earlier versions, and its files do not change. Format 2
/// added probes. Format 3 added the side of a port, probes on what is
/// inside an instance, and Verilog blocks. Format 4 added ports shown
/// as switches, buttons, clocks, lamps and digits, and probes that show
/// an ALU's operation by name. Format 6 added state machines and probes
/// that show a state by name. Format 7 added an input's value at the
/// start of a simulation, a port's note, and names for the values of a
/// probe.
pub fn format_of<'a>(modules: impl IntoIterator<Item = &'a Module>) -> u32 {
    let needs = |module: &Module| {
        let sided = module.ports.iter().any(|port| port.side != Side::Auto);
        let inside = module.probes.iter().any(|probe| !probe.is_own());
        let shown = module.ports.iter().any(|port| port.show != Show::Plain)
            || module.probes.iter().any(|probe| probe.radix == Radix::Op);
        let named = module
            .probes
            .iter()
            .any(|probe| probe.radix == Radix::State);
        let seventh = module
            .ports
            .iter()
            .any(|port| port.start.is_some() || !port.note.is_empty())
            || !module.names.is_empty()
            || module.probes.iter().any(|probe| probe.names.is_some());
        if seventh {
            7
        } else if module.fsm.is_some() || named {
            6
        } else if shown {
            4
        } else if sided || inside || module.verilog.is_some() {
            3
        } else if !module.probes.is_empty() {
            2
        } else {
            1
        }
    };
    modules.into_iter().map(needs).max().unwrap_or(1)
}

/// An expression is a number, or text in quotes.
impl<'de> Deserialize<'de> for Expr {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Expr, D::Error> {
        struct ExprVisitor;
        impl Visitor<'_> for ExprVisitor {
            type Value = Expr;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a number, or an expression in quotes")
            }

            fn visit_u64<E: de::Error>(self, number: u64) -> Result<Expr, E> {
                Ok(Expr::Int(number))
            }

            fn visit_i64<E: de::Error>(self, number: i64) -> Result<Expr, E> {
                u64::try_from(number)
                    .map(Expr::Int)
                    .map_err(|_| E::custom("a negative number"))
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<Expr, E> {
                Expr::parse(text).map_err(|error| E::custom(format!("`{text}`: {error}")))
            }
        }
        deserializer.deserialize_any(ExprVisitor)
    }
}

/// Reads a module file. The error, if any, starts with the line and
/// column.
pub fn read_module(text: &str) -> Result<Module, String> {
    let mut module: Module = ron::from_str(text).map_err(|error| error.to_string())?;
    // A `join` had two inputs, `HIGH` and `LOW`, before it had as many
    // as it is given, `A` the upper bits. One kept from then is read as
    // what it is now.
    for instance in module.instances.iter_mut().filter(|each| each.of == "join") {
        for (was, is) in [("HIGH", "A"), ("LOW", "B")] {
            if let Some(signal) = instance.conn.remove(was) {
                instance.conn.insert(is.to_owned(), signal);
            }
            if let Some(width) = instance.params.remove(&format!("{was}_WIDTH")) {
                instance.params.insert(format!("{is}_WIDTH"), width);
            }
        }
    }
    // An `add` had its carry in and out only with `CARRY` set; now it
    // always has them, and the setting is gone.
    for instance in module.instances.iter_mut().filter(|each| each.of == "add") {
        instance.params.remove("CARRY");
    }
    Ok(module)
}

/// True if the text has a comment outside a string. A save would lose it.
pub fn has_comments(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_string => {
                chars.next();
            }
            '"' => in_string = !in_string,
            '/' if !in_string && matches!(chars.peek(), Some('/' | '*')) => return true,
            _ => {}
        }
    }
    false
}

/// A string as RON writes one.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => write!(out, "\\u{{{:x}}}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A plain number as a number, anything else in quotes.
fn expr(expr: &Expr) -> String {
    match expr {
        Expr::Int(number) => number.to_string(),
        other => quoted(&other.to_string()),
    }
}

/// `, note: "..."` if there is a note.
fn note(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(", note: {}", quoted(text))
    }
}

/// A map of IDs to text, as `{"p_y": "1", "p_z": "a & b"}`.
fn text_map(map: &BTreeMap<Id, String>) -> String {
    let entries: Vec<String> = map
        .iter()
        .map(|(id, text)| format!("{}: {}", quoted(id), quoted(text)))
        .collect();
    format!("{{{}}}", entries.join(", "))
}

/// A module's state machine, a state or a transition to a line, what is
/// as it is by default left out.
fn write_fsm(out: &mut String, fsm: &crate::fsm::Fsm) {
    use crate::fsm::{Encoding, ResetKind};
    out.push_str("  fsm: Fsm(\n");
    writeln!(out, "    clock: {},", quoted(&fsm.clock)).unwrap();
    if let Some(reset) = &fsm.reset {
        let kind = match reset.kind {
            ResetKind::Sync => "",
            ResetKind::Async => ", kind: Async",
        };
        let low = if reset.low { ", low: true" } else { "" };
        writeln!(
            out,
            "    reset: Reset(port: {}{kind}{low}),",
            quoted(&reset.port)
        )
        .unwrap();
    }
    writeln!(out, "    start: {},", quoted(&fsm.start)).unwrap();
    match fsm.encoding {
        Encoding::Binary => {}
        Encoding::Gray => out.push_str("    encoding: Gray,\n"),
        Encoding::OneHot => out.push_str("    encoding: OneHot,\n"),
    }
    if fsm.safe {
        out.push_str("    safe: true,\n");
    }
    if !fsm.defaults.is_empty() {
        writeln!(out, "    defaults: {},", text_map(&fsm.defaults)).unwrap();
    }
    let outputs = |map: &BTreeMap<Id, String>| match map.is_empty() {
        true => String::new(),
        false => format!(", outputs: {}", text_map(map)),
    };
    let list = |out: &mut String, name: &str, records: Vec<String>| {
        if records.is_empty() {
            writeln!(out, "    {name}: [],").unwrap();
            return;
        }
        writeln!(out, "    {name}: [").unwrap();
        for record in records {
            writeln!(out, "      {record},").unwrap();
        }
        out.push_str("    ],\n");
    };
    let states = fsm.states.iter().map(|state| {
        format!(
            "State(id: {}, name: {}, x: {}, y: {}{}{})",
            quoted(&state.id),
            quoted(&state.name),
            state.x,
            state.y,
            outputs(&state.outputs),
            note(&state.note)
        )
    });
    list(out, "states", states.collect());
    let transitions = fsm.transitions.iter().map(|transition| {
        let when = match transition.when.is_empty() {
            true => String::new(),
            false => format!(", when: {}", quoted(&transition.when)),
        };
        format!(
            "Transition(id: {}, from: {}, to: {}{when}{})",
            quoted(&transition.id),
            quoted(&transition.from),
            quoted(&transition.to),
            outputs(&transition.outputs)
        )
    });
    list(out, "transitions", transitions.collect());
    out.push_str("  ),\n");
}

/// Writes a module file. Ports and parameters stay in their declared
/// order, which means something; everything else is in order of ID.
pub fn write_module(module: &Module) -> String {
    let mut out = String::from("Module(\n");
    writeln!(out, "  name: {},", quoted(&module.name)).unwrap();
    if !module.note.is_empty() {
        writeln!(out, "  note: {},", quoted(&module.note)).unwrap();
    }
    // A list of records, one to a line.
    let list = |out: &mut String, indent: &str, name: &str, records: Vec<String>| {
        if records.is_empty() {
            writeln!(out, "{indent}{name}: [],").unwrap();
            return;
        }
        writeln!(out, "{indent}{name}: [").unwrap();
        for record in records {
            writeln!(out, "{indent}  {record},").unwrap();
        }
        writeln!(out, "{indent}],").unwrap();
    };

    let params = module.params.iter().map(|param| {
        format!(
            "Param(name: {}, default: {})",
            quoted(&param.name),
            expr(&param.default)
        )
    });
    list(&mut out, "  ", "params", params.collect());

    let ports = module.ports.iter().map(|port| {
        let dir = match port.dir {
            Dir::In => "In",
            Dir::Out => "Out",
            Dir::InOut => "InOut",
        };
        let side = match port.side {
            Side::Auto => "",
            Side::Left => ", side: Left",
            Side::Right => ", side: Right",
        };
        let show = match port.show {
            Show::Plain => String::new(),
            Show::Switch => ", show: Switch".into(),
            Show::Button => ", show: Button".into(),
            Show::Clock => ", show: Clock".into(),
            Show::Lamp => ", show: Lamp".into(),
            Show::Digit => ", show: Digit".into(),
        };
        let start = port
            .start
            .map_or(String::new(), |value| format!(", start: {value}"));
        format!(
            "Port(id: {}, name: {}, dir: {dir}, width: {}{side}{show}{start}{})",
            quoted(&port.id),
            quoted(&port.name),
            expr(&port.width),
            note(&port.note)
        )
    });
    list(&mut out, "  ", "ports", ports.collect());

    let mut instances: Vec<_> = module.instances.iter().collect();
    instances.sort_by(|a, b| a.id.cmp(&b.id));
    let instances = instances.into_iter().map(|instance| {
        let map = |entries: Vec<String>| format!("{{{}}}", entries.join(", "));
        let params = instance
            .params
            .iter()
            .map(|(name, value)| format!("{}: {}", quoted(name), expr(value)));
        let conn = instance
            .conn
            .iter()
            .map(|(pin, signal)| format!("{}: {}", quoted(pin), quoted(signal)));
        format!(
            "Inst(id: {}, name: {}, of: {}, params: {}, conn: {}{})",
            quoted(&instance.id),
            quoted(&instance.name),
            quoted(&instance.of),
            map(params.collect()),
            map(conn.collect()),
            note(&instance.note)
        )
    });
    list(&mut out, "  ", "instances", instances.collect());

    let mut nets: Vec<_> = module.nets.iter().collect();
    nets.sort_by(|a, b| a.id.cmp(&b.id));
    let nets = nets.into_iter().map(|net| {
        format!(
            "Net(id: {}, name: {}, width: {}{})",
            quoted(&net.id),
            quoted(&net.name),
            expr(&net.width),
            note(&net.note)
        )
    });
    list(&mut out, "  ", "nets", nets.collect());

    // Only where there are any: a module without probes is written as
    // it was before there were probes.
    if !module.probes.is_empty() {
        let probes = module.probes.iter().map(|probe| {
            let radix = match probe.radix {
                Radix::Hex => "Hex",
                Radix::Bin => "Bin",
                Radix::Dec => "Dec",
                Radix::Signed => "Signed",
                Radix::Op => "Op",
                Radix::State => "State",
            };
            // The way to it, where it is inside an instance.
            let via = match probe.via.is_empty() {
                true => String::new(),
                false => {
                    let steps: Vec<String> = probe.via.iter().map(|step| quoted(step)).collect();
                    format!(", via: [{}]", steps.join(", "))
                }
            };
            let names = probe
                .names
                .as_ref()
                .map_or(String::new(), |set| format!(", names: {}", quoted(set)));
            format!(
                "Probe(id: {}, of: {}, radix: {radix}{via}{names})",
                quoted(&probe.id),
                quoted(&probe.of)
            )
        });
        list(&mut out, "  ", "probes", probes.collect());
    }

    // Only where there are any, as probes.
    if !module.names.is_empty() {
        let sets = module.names.iter().map(|set| {
            let values: Vec<String> = set
                .values
                .iter()
                .map(|(value, name)| format!("{value}: {}", quoted(name)))
                .collect();
            format!(
                "Names(name: {}, width: {}, values: {{{}}})",
                quoted(&set.name),
                set.width,
                values.join(", ")
            )
        });
        list(&mut out, "  ", "names", sets.collect());
    }

    if let Some(fsm) = &module.fsm {
        write_fsm(&mut out, fsm);
    }

    out.push_str("  geometry: Geometry(\n");
    let mut places: Vec<_> = module.geometry.places.iter().collect();
    places.sort_by(|a, b| a.of.cmp(&b.of));
    let places = places.into_iter().map(|place| {
        format!(
            "Place(of: {}, x: {}, y: {}, rot: {})",
            quoted(&place.of),
            place.x,
            place.y,
            place.rot
        )
    });
    list(&mut out, "    ", "places", places.collect());
    let mut wires: Vec<_> = module.geometry.wires.iter().collect();
    wires.sort_by(|a, b| a.id.cmp(&b.id));
    let wires = wires.into_iter().map(|wire| {
        let path: Vec<String> = wire
            .path
            .iter()
            .map(|(x, y)| format!("({x}, {y})"))
            .collect();
        let hand = if wire.hand { ", hand: true" } else { "" };
        format!(
            "Wire(id: {}, net: {}, path: [{}]{hand})",
            quoted(&wire.id),
            quoted(&wire.net),
            path.join(", ")
        )
    });
    list(&mut out, "    ", "wires", wires.collect());
    out.push_str("  ),\n)\n");
    out
}

/// What `creda.toml` holds.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectFile {
    pub name: String,
    /// The module simulation starts from.
    pub top: String,
    /// The version of the file format the project is written in.
    pub format: u32,
    /// How its registers power up when it is simulated in the page, if
    /// not as X: `"zero"`. A project that says so is in format 5.
    #[serde(default)]
    pub power_up: Option<String>,
}

pub fn read_project_file(text: &str) -> Result<ProjectFile, String> {
    let file: ProjectFile = toml::from_str(text).map_err(|error| error.to_string())?;
    if let Some(other) = file
        .power_up
        .as_deref()
        .filter(|each| !matches!(*each, "x" | "zero"))
    {
        return Err(format!("power_up is \"x\" or \"zero\", not \"{other}\""));
    }
    match file.format {
        1..=FORMAT => Ok(file),
        other => Err(format!(
            "the project is in format {other}, and this version of creda reads up to format {FORMAT}"
        )),
    }
}

/// Puts a project together from the text of its files: `creda.toml`, and
/// each file of `modules/` with its name. A module file must hold the
/// module its name says, so a module is found by name without reading
/// every file.
pub fn read_project(project_file: &str, modules: &[(String, String)]) -> Result<Project, String> {
    read_project_with(project_file, modules, &[])
}

/// The same for a project with Verilog blocks: for each, its name and
/// the text of its two files in `verilog/`, the Verilog and the
/// netlist made of it.
pub fn read_project_with(
    project_file: &str,
    modules: &[(String, String)],
    verilog: &[(String, String, String)],
) -> Result<Project, String> {
    let mut project = read_drawn(project_file, modules)?;
    for (name, source, netlist) in verilog {
        let at = |error: String| format!("verilog/{name}.json: {error}");
        if project.modules.contains_key(name) {
            return Err(at(format!("there is a module `{name}` drawn as well")));
        }
        let module = crate::verilog::read(name, source, netlist).map_err(at)?;
        project.modules.insert(name.clone(), module);
    }
    if !project.modules.contains_key(&project.top) {
        return Err(format!(
            "creda.toml: the top module `{}` has no file in modules/",
            project.top
        ));
    }
    // A module may not have the name of a block of the library: it
    // would be placed and simulated as the block. One kept from before
    // the library had a block of that name is refused, not read as the
    // block.
    if let Some(name) = project
        .modules
        .keys()
        .find(|name| crate::library::block(name).is_some())
    {
        return Err(format!(
            "the module `{name}` has the name of a block of the library, and would be taken for it: rename it, its file and where it is placed, to open the project"
        ));
    }
    widen(&mut project);
    Ok(project)
}

/// Drawings made when every symbol was 4 units wide, brought up to now,
/// when a module's symbol is as wide as its pins' names need: in each
/// drawing that agrees with the old widths, the wire ends on pins that
/// moved go to where the pins are now. (A pin moved out along the wire
/// leaving it still touches it, but the wire would start inside the
/// body.) Done once: then no wire ends where a pin was, and a drawing
/// made for the new widths does not agree with the old.
fn widen(project: &mut Project) {
    let symbols = project.clone();
    let before = crate::symbol::AtFixedWidth(&symbols);
    for module in project.modules.values_mut() {
        if module.geometry.wires.is_empty()
            || !crate::geometry::disagreements(module, &before).is_empty()
        {
            continue;
        }
        for command in crate::editor::follow_symbols(module, &before, &symbols) {
            // A wire this cannot move is left, and said where it is drawn.
            let _ = module.apply(&command);
        }
    }
}

fn read_drawn(project_file: &str, modules: &[(String, String)]) -> Result<Project, String> {
    let file = read_project_file(project_file).map_err(|error| format!("creda.toml: {error}"))?;
    let mut project = Project {
        name: file.name,
        top: file.top,
        modules: Default::default(),
    };
    for (file_name, text) in modules {
        let at = |error: String| format!("modules/{file_name}: {error}");
        let Some(stem) = file_name.strip_suffix(".ron") else {
            return Err(at("a module file ends in `.ron`".into()));
        };
        let module = read_module(text).map_err(at)?;
        if module.name != stem {
            return Err(at(format!(
                "the file holds module `{}`; it should hold `{stem}`",
                module.name
            )));
        }
        project.modules.insert(module.name.clone(), module);
    }
    Ok(project)
}

pub fn write_project_file(file: &ProjectFile) -> String {
    let mut text = format!(
        "name = {}\ntop = {}\nformat = {}\n",
        quoted(&file.name),
        quoted(&file.top),
        file.format
    );
    if let Some(power_up) = &file.power_up {
        text.push_str(&format!("power_up = {}\n", quoted(power_up)));
    }
    text
}

/// Where the contents of a memory are kept in a project: by the name of
/// its module and of its instance.
pub fn memory_path(module: &str, instance: &str) -> String {
    format!("memory/{module}.{instance}.hex")
}

/// Puts the contents of memories into the modules they belong to: each
/// is a file of `memory/`, named `module.instance.hex`, and its text.
/// A file for an instance there is not is refused, with which.
pub fn read_memories(project: &mut Project, files: &[(String, String)]) -> Result<(), String> {
    for (file, text) in files {
        let at = |what: String| format!("memory/{file}: {what}");
        let named = file
            .strip_suffix(".hex")
            .and_then(|name| name.split_once('.'));
        let Some((module_name, instance_name)) = named else {
            return Err(at("not a name of the form `module.instance.hex`".to_owned()));
        };
        let Some(module) = project.modules.get_mut(module_name) else {
            return Err(at(format!("there is no module `{module_name}`")));
        };
        let instance = module
            .instances
            .iter()
            .find(|each| each.name == instance_name);
        let Some(instance) = instance else {
            return Err(at(format!(
                "there is no instance `{instance_name}` in `{module_name}`"
            )));
        };
        module.memories.insert(instance.id.clone(), text.clone());
    }
    Ok(())
}

/// The files of the contents of a project's memories, by their paths:
/// of each instance there still is.
pub fn memory_files(project: &Project) -> Vec<(String, String)> {
    let mut files = Vec::new();
    for (name, module) in &project.modules {
        for (id, text) in &module.memories {
            if let Some(instance) = module.instances.iter().find(|each| each.id == *id) {
                files.push((memory_path(name, &instance.name), text.clone()));
            }
        }
    }
    files.sort();
    files
}

/// The contents of a memory of `size` words of `width` bits, from the
/// text of its file: hex words, the first at address 0, any number to a
/// line, with `_` in them as wished and `//` to the end of a line a
/// comment. A word of `x` is unknown. Words past those given are
/// unknown too, and power up as the simulation does.
pub fn read_memory(text: &str, width: u32, size: u64) -> Result<creda_core::Value, String> {
    use creda_core::{Bit, Value};
    let mut words: Vec<Value> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("");
        for word in line.split_whitespace() {
            let at = |what: String| format!("line {}: {what}", number + 1);
            if words.len() as u64 >= size {
                return Err(at(format!("more than the {size} words it holds")));
            }
            let digits: String = word.chars().filter(|c| *c != '_').collect();
            if digits.eq_ignore_ascii_case("x") {
                words.push(Value::filled(width, Bit::X));
                continue;
            }
            let value = u128::from_str_radix(&digits, 16)
                .ok()
                .filter(|value| width >= 128 || value >> width == 0)
                .ok_or_else(|| at(format!("`{word}` is not a word of {width} bits in hex")))?;
            let low = Value::from_u64(width.min(64), value as u64);
            let high = Value::from_u64(width.saturating_sub(64), (value >> 64) as u64);
            words.push(Value::concat([&low, &high]));
        }
    }
    let rest = Value::filled((size - words.len() as u64) as u32 * width, Bit::X);
    Ok(Value::concat(words.iter().chain([&rest])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = r#"Module(
  name: "counter",
  note: "counts when enabled",
  params: [
    Param(name: "WIDTH", default: 8),
  ],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: "WIDTH"),
  ],
  instances: [
    Inst(id: "u_inc", name: "inc", of: "add", params: {"WIDTH": "WIDTH"}, conn: {"A": "p_q", "B": "n_one", "Y": "n_next"}),
    Inst(id: "u_one", name: "one", of: "const", params: {"VALUE": 1, "WIDTH": "WIDTH"}, conn: {"Y": "n_one"}, note: "the step"),
  ],
  nets: [
    Net(id: "n_next", name: "next", width: "WIDTH"),
    Net(id: "n_one", name: "one", width: "WIDTH", note: "always 1"),
  ],
  geometry: Geometry(
    places: [
      Place(of: "u_inc", x: 12, y: 8, rot: 0),
    ],
    wires: [
      Wire(id: "w_a", net: "n_next", path: [(16, 9), (24, 9), (24, 14)], hand: true),
      Wire(id: "w_b", net: "n_one", path: [(4, 10), (12, 10)]),
    ],
  ),
)
"#;

    #[test]
    fn reads_and_writes_the_same_text() {
        let module = read_module(COUNTER).unwrap();
        assert_eq!(module.name, "counter");
        assert_eq!(module.ports[1].width, Expr::name("WIDTH"));
        assert_eq!(module.instances[1].params["VALUE"], Expr::Int(1));
        assert!(module.geometry.wires[0].hand && !module.geometry.wires[1].hand);
        assert_eq!(module.problems(), Vec::<String>::new());
        assert_eq!(write_module(&module), COUNTER);
    }

    #[test]
    fn writes_in_a_fixed_order_whatever_order_it_read() {
        let mut module = read_module(COUNTER).unwrap();
        module.instances.reverse();
        module.nets.reverse();
        module.geometry.wires.reverse();
        assert_eq!(write_module(&module), COUNTER);
    }

    #[test]
    fn leaves_out_what_is_empty() {
        let text = "Module(\n  name: \"empty\",\n  params: [],\n  ports: [],\n  instances: [],\n  nets: [],\n  \
                    geometry: Geometry(\n    places: [],\n    wires: [],\n  ),\n)\n";
        assert_eq!(
            write_module(&read_module("Module(name: \"empty\")").unwrap()),
            text
        );
    }

    #[test]
    fn errors_say_where() {
        let error = read_module(&COUNTER.replace("dir: Out", "dir: Sideways")).unwrap_err();
        assert!(
            error.starts_with("9:") && error.contains("Sideways"),
            "{error}"
        );
        let error =
            read_module(&COUNTER.replace("width: \"WIDTH\"),\n  ],", "width: \"WIDTH +\"),\n  ],"))
                .unwrap_err();
        assert!(
            error.contains("`WIDTH +`: the expression ends too soon"),
            "{error}"
        );
        let error = read_module(&COUNTER.replace("name: \"clk\"", "nam: \"clk\"")).unwrap_err();
        assert!(error.starts_with("8:") && error.contains("nam"), "{error}");
    }

    #[test]
    fn finds_comments_but_not_in_strings() {
        assert!(has_comments("Module( // the top\n name: \"m\")"));
        assert!(has_comments("Module(/* old */ name: \"m\")"));
        assert!(!has_comments(
            "Module(name: \"a // b\", note: \"x \\\" // y\")"
        ));
        assert!(!has_comments(COUNTER));
    }

    #[test]
    fn strings_survive_awkward_characters() {
        let mut module = read_module(COUNTER).unwrap();
        module.note = "a \"quoted\" \\ back\nslash\ttab \u{1} é 日本".into();
        module.nets[0].note = "// not a comment".into();
        assert_eq!(read_module(&write_module(&module)).unwrap(), module);
    }

    #[test]
    fn puts_a_project_together() {
        let toml = "name = \"demo\"\ntop = \"counter\"\nformat = 1\n";
        let file = |name: &str| (name.to_owned(), COUNTER.to_owned());
        let project = read_project(toml, &[file("counter.ron")]).unwrap();
        assert_eq!(
            (project.name.as_str(), project.top.as_str()),
            ("demo", "counter")
        );
        assert!(project.modules.contains_key("counter"));

        let error = read_project(toml, &[file("other.ron")]).unwrap_err();
        assert_eq!(
            error,
            "modules/other.ron: the file holds module `counter`; it should hold `other`"
        );
        let error = read_project(toml, &[]).unwrap_err();
        assert_eq!(
            error,
            "creda.toml: the top module `counter` has no file in modules/"
        );
        let error = read_project(toml, &[("counter.ron".into(), "Module(".into())]).unwrap_err();
        assert!(error.starts_with("modules/counter.ron: 1:"), "{error}");
        assert!(
            read_project("top = 3", &[])
                .unwrap_err()
                .starts_with("creda.toml: ")
        );
    }

    #[test]
    fn project_files() {
        let file = ProjectFile {
            name: "my \"first\"".into(),
            top: "counter".into(),
            format: 1,
            power_up: None,
        };
        let text = write_project_file(&file);
        assert_eq!(
            text,
            "name = \"my \\\"first\\\"\"\ntop = \"counter\"\nformat = 1\n"
        );
        assert_eq!(read_project_file(&text).unwrap(), file);
        let error = read_project_file("name = \"x\"\ntop = \"y\"\nformat = 9\n").unwrap_err();
        assert!(
            error.contains("format 9") && error.contains("up to format 7"),
            "{error}"
        );
        assert!(
            read_project_file("name = \"x\"\n")
                .unwrap_err()
                .contains("top")
        );
        // How it powers up, kept and read again; only x or zero.
        let zero = ProjectFile {
            format: 5,
            power_up: Some("zero".into()),
            ..file
        };
        let text = write_project_file(&zero);
        assert!(
            text.ends_with("format = 5\npower_up = \"zero\"\n"),
            "{text}"
        );
        assert_eq!(read_project_file(&text).unwrap(), zero);
        assert!(
            read_project_file("name = \"x\"\ntop = \"y\"\nformat = 5\npower_up = \"one\"\n")
                .unwrap_err()
                .contains("not \"one\"")
        );
    }
}
