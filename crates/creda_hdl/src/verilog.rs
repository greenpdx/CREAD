//! Writing a module as structural Verilog: one instance per cell, with
//! the cells being the Yosys ones, whose Verilog models are in `simlib.v`.
//!
//! This is the form the reference simulations run, so anything CReda can
//! hold as a netlist can be handed to Icarus Verilog and compared.

use std::fmt::{self, Write as _};

use creda_core::Bit;
use creda_core::ir::{BitRef, Dir, Module, Param};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WriteError(pub String);

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot write as Verilog: {}", self.0)
    }
}

impl std::error::Error for WriteError {}

/// A Verilog identifier, escaped if it has unusual characters.
fn identifier(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty();
    // An escaped identifier ends at the space.
    if plain {
        name.to_owned()
    } else {
        format!("\\{name} ")
    }
}

fn range(width: usize) -> String {
    if width == 1 {
        String::new()
    } else {
        format!("[{}:0] ", width - 1)
    }
}

/// Writes `module`. Every wire that is used must belong to a port or to a
/// net; the first port or net to mention a wire names it. A net that only
/// renames wires another net already names is left out.
pub fn write_module(module: &Module) -> Result<String, WriteError> {
    // The names that can own wires: ports first, then nets.
    let named: Vec<(&str, &[BitRef], Option<Dir>)> = module
        .ports
        .iter()
        .map(|port| (port.name.as_str(), &port.bits[..], Some(port.dir)))
        .chain(
            module
                .nets
                .iter()
                .filter(|net| module.ports.iter().all(|port| port.name != net.name))
                .map(|net| (net.name.as_str(), &net.bits[..], None)),
        )
        .collect();
    let mut owner: Vec<Option<(usize, usize)>> = vec![None; module.wire_count as usize];
    let mut owned = vec![0usize; named.len()];
    for (index, (_, bits, _)) in named.iter().enumerate() {
        for (position, bit) in bits.iter().enumerate() {
            if let BitRef::Wire(wire) = *bit
                && owner[wire as usize].is_none()
            {
                owner[wire as usize] = Some((index, position));
                owned[index] += 1;
            }
        }
    }

    // An expression for some bits: a name, a part of one, a constant, or a
    // concatenation of those, most significant first.
    let expression = |bits: &[BitRef], what: &dyn Fn() -> String| -> Result<String, WriteError> {
        enum Run {
            Net {
                index: usize,
                low: usize,
                width: usize,
            },
            Const(Vec<Bit>),
        }
        let mut runs: Vec<Run> = Vec::new();
        for bit in bits {
            match *bit {
                BitRef::Const(constant) => match runs.last_mut() {
                    Some(Run::Const(constants)) => constants.push(constant),
                    _ => runs.push(Run::Const(vec![constant])),
                },
                BitRef::Wire(wire) => {
                    let Some((index, position)) = owner[wire as usize] else {
                        return Err(WriteError(format!(
                            "{} uses a wire that has no name",
                            what()
                        )));
                    };
                    match runs.last_mut() {
                        Some(Run::Net {
                            index: last,
                            low,
                            width,
                        }) if *last == index && *low + *width == position => {
                            *width += 1;
                        }
                        _ => runs.push(Run::Net {
                            index,
                            low: position,
                            width: 1,
                        }),
                    }
                }
            }
        }
        let parts: Vec<String> = runs
            .iter()
            .rev()
            .map(|run| match run {
                Run::Const(constants) => {
                    let digits: String = constants.iter().rev().map(|bit| bit.to_char()).collect();
                    format!("{}'b{digits}", constants.len())
                }
                &Run::Net { index, low, width } => {
                    let (name, all, _) = named[index];
                    let name = identifier(name);
                    // An escaped name keeps the space that ends it.
                    if low == 0 && width == all.len() {
                        name
                    } else if width == 1 {
                        format!("{name}[{low}]")
                    } else {
                        format!("{name}[{}:{low}]", low + width - 1)
                    }
                }
            })
            .collect();
        match &parts[..] {
            // A port of no bits, as a memory with no write port has.
            [] if bits.is_empty() => Ok(String::new()),
            [] => Err(WriteError(format!("{} is connected to nothing", what()))),
            [only] => Ok(only.clone()),
            _ => Ok(format!("{{{}}}", parts.join(", "))),
        }
    };

    let mut out = String::new();
    let ports: Vec<String> = module
        .ports
        .iter()
        .map(|port| identifier(&port.name))
        .collect();
    writeln!(
        out,
        "module {}({});",
        identifier(&module.name),
        ports.join(", ")
    )
    .unwrap();
    for (index, &(name, bits, dir)) in named.iter().enumerate() {
        let keyword = match dir {
            Some(Dir::In) => "input",
            Some(Dir::Out) => "output",
            Some(Dir::InOut) => "inout",
            // A net that names no wire of its own is only another name.
            None if owned[index] == 0 => continue,
            None => "wire",
        };
        if owned[index] != bits.len() {
            return Err(WriteError(format!(
                "`{name}` shares some of its wires with an earlier name"
            )));
        }
        writeln!(
            out,
            "  {keyword} {}{};",
            range(bits.len()),
            identifier(name)
        )
        .unwrap();
    }

    for instance in &module.instances {
        let params: Vec<String> = instance
            .params
            .iter()
            .filter_map(|(name, value)| match value {
                Param::Bits(value) if value.width() == 0 => None,
                Param::Bits(value) => Some(format!(".{name}({}'b{value})", value.width())),
                // A string as Verilog writes one: `\` and `"` escaped.
                Param::Str(text) => Some(format!(
                    ".{name}(\"{}\")",
                    text.replace('\\', "\\\\").replace('"', "\\\"")
                )),
            })
            .collect();
        let mut conns = Vec::new();
        for conn in &instance.conns {
            let what = || format!("port {} of `{}`", conn.port, instance.name);
            conns.push(format!(
                ".{}({})",
                conn.port,
                expression(&conn.bits, &what)?
            ));
        }
        let params = if params.is_empty() {
            String::new()
        } else {
            format!("#({}) ", params.join(", "))
        };
        writeln!(
            out,
            "  {} {params}{} ({});",
            identifier(&instance.kind).trim_end(),
            identifier(&instance.name).trim_end(),
            conns.join(", ")
        )
        .unwrap();
    }
    out.push_str("endmodule\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use creda_core::Value;
    use creda_core::ir::{Conn, Instance, Net, Port};

    use super::*;

    fn w(range: std::ops::Range<u32>) -> Vec<BitRef> {
        range.map(BitRef::Wire).collect()
    }

    fn net(name: &str, bits: Vec<BitRef>) -> Net {
        Net {
            name: name.into(),
            bits,
            public: true,
            init: None,
            src: None,
        }
    }

    fn adder() -> Module {
        let conn = |port: &str, dir, bits| Conn {
            port: port.into(),
            dir: Some(dir),
            bits,
        };
        // y = a[3:1] + {b, 1'bx, 1'b1}
        let mut b = w(4..5);
        b.splice(0..0, [BitRef::Const(Bit::One), BitRef::Const(Bit::X)]);
        Module {
            name: "top".into(),
            wire_count: 9,
            ports: vec![
                Port {
                    name: "a".into(),
                    dir: Dir::In,
                    bits: w(0..4),
                },
                Port {
                    name: "b".into(),
                    dir: Dir::In,
                    bits: w(4..5),
                },
            ],
            nets: vec![net("a", w(0..4)), net("y", w(5..9)), net("alias", w(5..7))],
            instances: vec![Instance {
                name: "$add$1".into(),
                kind: "$add".into(),
                public: false,
                params: BTreeMap::from([
                    ("A_WIDTH".to_owned(), Param::Bits(Value::from_u64(4, 3))),
                    ("NAME".to_owned(), Param::Str("sum".into())),
                ]),
                conns: vec![
                    conn("A", Dir::In, w(1..4)),
                    conn("B", Dir::In, b),
                    conn("Y", Dir::Out, w(5..9)),
                ],
                src: None,
            }],
        }
    }

    #[test]
    fn writes_cells_as_instances() {
        let text = write_module(&adder()).unwrap();
        assert_eq!(
            text,
            "module top(a, b);\n  input [3:0] a;\n  input b;\n  wire [3:0] y;\n  \
             \\$add #(.A_WIDTH(4'b0011), .NAME(\"sum\")) \\$add$1 (.A(a[3:1]), .B({b, 2'bx1}), .Y(y));\n\
             endmodule\n"
        );
    }

    #[test]
    fn refuses_what_has_no_name() {
        let mut module = adder();
        module
            .nets
            .retain(|net| net.name != "y" && net.name != "alias");
        let error = write_module(&module).unwrap_err().to_string();
        assert!(
            error.contains("port Y of `$add$1` uses a wire that has no name"),
            "{error}"
        );

        let mut module = adder();
        module.nets.push(net("half", w(7..10)));
        module.wire_count = 10;
        let error = write_module(&module).unwrap_err().to_string();
        assert!(error.contains("`half` shares some of its wires"), "{error}");
    }
}
