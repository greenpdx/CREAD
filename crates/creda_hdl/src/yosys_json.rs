//! Reader for netlists written by Yosys `write_json`.
//!
//! The format is bit level. Every bit of every net has an integer ID that
//! is unique within its module, and a connection is a list of those IDs or
//! of the constant strings `"0" "1" "x" "z"`, least significant first.
//! Parameters and attributes are strings of binary digits, most significant
//! first, or free text.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use creda_core::ir::{BitRef, Conn, Design, Dir, Instance, Module, Net, Param, Port};
use creda_core::{Bit, Value};
use indexmap::IndexMap;
use serde::Deserialize;

#[derive(Debug)]
pub enum ReadError {
    Json(serde_json::Error),
    /// The file has no module that can be the top.
    NoTop(String),
    /// Something in a module that the reader cannot represent.
    Invalid {
        module: String,
        what: String,
    },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Json(error) => write!(f, "not a Yosys JSON netlist: {error}"),
            ReadError::NoTop(why) => write!(f, "cannot choose a top module: {why}"),
            ReadError::Invalid { module, what } => write!(f, "module `{module}`: {what}"),
        }
    }
}

impl std::error::Error for ReadError {}

#[derive(Deserialize)]
struct JsonDesign {
    modules: IndexMap<String, JsonModule>,
}

#[derive(Deserialize)]
struct JsonModule {
    #[serde(default)]
    attributes: IndexMap<String, JsonText>,
    #[serde(default)]
    ports: IndexMap<String, JsonPort>,
    #[serde(default)]
    cells: IndexMap<String, JsonCell>,
    #[serde(default)]
    memories: IndexMap<String, serde_json::Value>,
    #[serde(default)]
    netnames: IndexMap<String, JsonNet>,
}

#[derive(Deserialize)]
struct JsonPort {
    direction: String,
    bits: Vec<JsonBit>,
}

#[derive(Deserialize)]
struct JsonCell {
    #[serde(default)]
    hide_name: u8,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: IndexMap<String, JsonText>,
    #[serde(default)]
    attributes: IndexMap<String, JsonText>,
    #[serde(default)]
    port_directions: IndexMap<String, String>,
    #[serde(default)]
    connections: IndexMap<String, Vec<JsonBit>>,
}

#[derive(Deserialize)]
struct JsonNet {
    #[serde(default)]
    hide_name: u8,
    bits: Vec<JsonBit>,
    #[serde(default)]
    attributes: IndexMap<String, JsonText>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum JsonBit {
    Id(u64),
    Const(String),
}

/// A parameter or attribute value. Yosys writes integers only when asked
/// for its compatibility mode; normally everything is a string.
#[derive(Deserialize)]
#[serde(untagged)]
enum JsonText {
    Number(i64),
    Text(String),
}

impl JsonText {
    fn to_param(&self) -> Param {
        match self {
            JsonText::Number(number) => Param::Bits(Value::from_u64(32, *number as u64)),
            JsonText::Text(text) => {
                let is_bits = |s: &str| !s.is_empty() && s.chars().all(|c| "01xz".contains(c));
                if is_bits(text) {
                    return Param::Bits(Value::from_binary_str(text).expect("checked digits"));
                }
                // A text value that happens to look like binary digits is
                // written with one trailing space to tell it apart.
                match text.strip_suffix(' ') {
                    Some(stripped) if is_bits(stripped) => Param::Str(stripped.to_owned()),
                    _ => Param::Str(text.clone()),
                }
            }
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            JsonText::Text(text) => Some(text),
            JsonText::Number(_) => None,
        }
    }
}

/// Reads a netlist. The top module is `top` if given, else the module Yosys
/// marked as top, else the only module in the file.
pub fn read(text: &str, top: Option<&str>) -> Result<Design, ReadError> {
    let json: JsonDesign = serde_json::from_str(text).map_err(ReadError::Json)?;

    let marked = json
        .modules
        .iter()
        .find(|(_, module)| module.attributes.contains_key("top"))
        .map(|(name, _)| name.as_str());
    let top_name = match top.or(marked) {
        Some(name) => name.to_owned(),
        None if json.modules.len() == 1 => json.modules.keys().next().expect("one module").clone(),
        None if json.modules.is_empty() => {
            return Err(ReadError::NoTop("the file has no modules".into()));
        }
        None => {
            return Err(ReadError::NoTop(format!(
                "the file has {} modules and none is marked as top; name one",
                json.modules.len()
            )));
        }
    };

    let modules: Vec<Module> = json
        .modules
        .iter()
        // A blackbox has ports but no contents. Leaving it out means an
        // instance of it is reported as an unknown cell.
        .filter(|(_, module)| !module.attributes.contains_key("blackbox"))
        .map(|(name, module)| read_module(name, module))
        .collect::<Result<_, _>>()?;
    let top = modules
        .iter()
        .position(|module| module.name == top_name)
        .ok_or_else(|| ReadError::NoTop(format!("there is no module named `{top_name}`")))?;
    Ok(Design { modules, top })
}

fn read_module(name: &str, json: &JsonModule) -> Result<Module, ReadError> {
    let invalid = |what: String| ReadError::Invalid {
        module: name.to_owned(),
        what,
    };
    if let Some(memory) = json.memories.keys().next() {
        return Err(invalid(format!(
            "memory `{memory}` was not collected into a $mem_v2 cell; \
             run the passes in scripts/elab.ys"
        )));
    }

    // Yosys bit IDs are sparse and start at 2; wires are dense from 0.
    let mut wires: HashMap<u64, u32> = HashMap::new();
    let mut bits = |json: &[JsonBit], context: &str| -> Result<Vec<BitRef>, ReadError> {
        json.iter()
            .map(|bit| match bit {
                JsonBit::Id(id) => {
                    let next = wires.len() as u32;
                    Ok(BitRef::Wire(*wires.entry(*id).or_insert(next)))
                }
                JsonBit::Const(text) => {
                    let mut chars = text.chars();
                    match (chars.next().and_then(Bit::from_char), chars.next()) {
                        (Some(bit), None) => Ok(BitRef::Const(bit)),
                        _ => Err(invalid(format!("{context} has a bit written as `{text}`"))),
                    }
                }
            })
            .collect()
    };
    let dir = |text: &str| match text {
        "input" => Some(Dir::In),
        "output" => Some(Dir::Out),
        "inout" => Some(Dir::InOut),
        _ => None,
    };
    let src = |attributes: &IndexMap<String, JsonText>| {
        attributes
            .get("src")
            .and_then(JsonText::as_str)
            .map(str::to_owned)
    };

    let mut module = Module {
        name: name.to_owned(),
        ..Module::default()
    };

    for (port_name, port) in &json.ports {
        module.ports.push(Port {
            name: port_name.clone(),
            dir: dir(&port.direction).ok_or_else(|| {
                invalid(format!(
                    "port `{port_name}` has direction `{}`",
                    port.direction
                ))
            })?,
            bits: bits(&port.bits, &format!("port `{port_name}`"))?,
        });
    }

    for (net_name, net) in &json.netnames {
        let init = match net.attributes.get("init").map(JsonText::to_param) {
            Some(Param::Bits(value)) => Some(value),
            _ => None,
        };
        module.nets.push(Net {
            name: net_name.clone(),
            bits: bits(&net.bits, &format!("net `{net_name}`"))?,
            public: net.hide_name == 0,
            init,
            src: src(&net.attributes),
        });
    }

    for (cell_name, cell) in &json.cells {
        let params: BTreeMap<String, Param> = cell
            .parameters
            .iter()
            .map(|(key, value)| (key.clone(), value.to_param()))
            .collect();
        let mut conns = Vec::with_capacity(cell.connections.len());
        for (port, connection) in &cell.connections {
            conns.push(Conn {
                port: port.clone(),
                dir: cell.port_directions.get(port).and_then(|text| dir(text)),
                bits: bits(connection, &format!("cell `{cell_name}` port `{port}`"))?,
            });
        }
        module.instances.push(Instance {
            name: cell_name.clone(),
            kind: cell.kind.clone(),
            public: cell.hide_name == 0,
            params,
            conns,
            src: src(&cell.attributes),
        });
    }

    module.wire_count = wires.len() as u32;
    Ok(module)
}

/// Writes a design as Yosys's `write_json` does, in the form [`read`]
/// takes: what CReda makes of Verilog kept where Yosys's would be.
pub fn write(design: &Design, creator: &str) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"creator\": {},\n", text(creator)));
    out.push_str("  \"modules\": {\n");
    for (index, module) in design.modules.iter().enumerate() {
        let top = index == design.top;
        out.push_str(&format!("    {}: {{\n", text(&module.name)));
        let attributes = if top {
            format!("\"top\": {}", text(&format!("{}1", "0".repeat(31))))
        } else {
            String::new()
        };
        out.push_str(&format!("      \"attributes\": {{{attributes}}},\n"));
        // Ports, in order.
        let ports: Vec<String> = module
            .ports
            .iter()
            .map(|port| {
                let direction = match port.dir {
                    Dir::In => "input",
                    Dir::Out => "output",
                    Dir::InOut => "inout",
                };
                format!(
                    "        {}: {{\"direction\": \"{direction}\", \"bits\": {}}}",
                    text(&port.name),
                    bits(&port.bits)
                )
            })
            .collect();
        out.push_str(&format!(
            "      \"ports\": {{\n{}\n      }},\n",
            ports.join(",\n")
        ));
        let cells: Vec<String> = module
            .instances
            .iter()
            .map(|cell| {
                let params: Vec<String> = cell.params.iter().map(|(name, value)| format!("{}: {}", text(name), param(value))).collect();
                let directions: Vec<String> = cell
                    .conns
                    .iter()
                    .filter_map(|conn| {
                        let dir = match conn.dir? {
                            Dir::In => "input",
                            Dir::Out => "output",
                            Dir::InOut => "inout",
                        };
                        Some(format!("{}: \"{dir}\"", text(&conn.port)))
                    })
                    .collect();
                let connections: Vec<String> = cell.conns.iter().map(|conn| format!("{}: {}", text(&conn.port), bits(&conn.bits))).collect();
                let src = cell.src.as_ref().map(|src| format!("\"src\": {}", text(src))).unwrap_or_default();
                format!(
                    "        {}: {{\"hide_name\": {}, \"type\": {}, \"parameters\": {{{}}}, \"attributes\": {{{src}}}, \"port_directions\": {{{}}}, \"connections\": {{{}}}}}",
                    text(&cell.name),
                    u8::from(!cell.public),
                    text(&cell.kind),
                    params.join(", "),
                    directions.join(", "),
                    connections.join(", ")
                )
            })
            .collect();
        out.push_str(&format!(
            "      \"cells\": {{\n{}\n      }},\n",
            cells.join(",\n")
        ));
        let nets: Vec<String> = module
            .nets
            .iter()
            .map(|net| {
                let mut attributes = Vec::new();
                if let Some(init) = &net.init {
                    attributes.push(format!("\"init\": {}", text(&format!("{init}"))));
                }
                if let Some(src) = &net.src {
                    attributes.push(format!("\"src\": {}", text(src)));
                }
                format!(
                    "        {}: {{\"hide_name\": {}, \"bits\": {}, \"attributes\": {{{}}}}}",
                    text(&net.name),
                    u8::from(!net.public),
                    bits(&net.bits),
                    attributes.join(", ")
                )
            })
            .collect();
        out.push_str(&format!(
            "      \"netnames\": {{\n{}\n      }}\n",
            nets.join(",\n")
        ));
        out.push_str(if index + 1 == design.modules.len() {
            "    }\n"
        } else {
            "    },\n"
        });
    }
    out.push_str("  }\n}\n");
    out
}

/// Bits as Yosys numbers them: a wire from 2, a constant its digit.
fn bits(bits: &[BitRef]) -> String {
    let each: Vec<String> = bits
        .iter()
        .map(|bit| match bit {
            BitRef::Wire(wire) => (u64::from(*wire) + 2).to_string(),
            BitRef::Const(bit) => format!("\"{}\"", bit.to_char()),
        })
        .collect();
    format!("[{}]", each.join(", "))
}

/// A parameter: binary digits, the most significant first, or text (with
/// a space after it if it looks like digits).
fn param(value: &Param) -> String {
    match value {
        Param::Bits(value) => text(&format!("{value}")),
        Param::Str(words) => {
            let looks = !words.is_empty() && words.chars().all(|c| "01xz".contains(c));
            text(&if looks {
                format!("{words} ")
            } else {
                words.clone()
            })
        }
    }
}

fn text(words: &str) -> String {
    serde_json::to_string(words).expect("a string")
}
