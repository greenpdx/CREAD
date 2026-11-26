//! The Yosys JSON reader on small hand written netlists.

use creda_core::ir::{BitRef, Dir, Param};
use creda_core::{Bit, Value};
use creda_hdl::yosys_json::{ReadError, read};

const ADDER: &str = r#"{
  "creator": "Yosys",
  "modules": {
    "adder": {
      "attributes": { "top": "00000000000000000000000000000001", "src": "adder.v:1.1-5.10" },
      "ports": {
        "a": { "direction": "input", "bits": [ 2, 3 ] },
        "y": { "direction": "output", "bits": [ 4, 5, "0" ] }
      },
      "cells": {
        "$add$adder.v:3$1": {
          "hide_name": 1,
          "type": "$add",
          "parameters": {
            "A_SIGNED": "00000000000000000000000000000000",
            "A_WIDTH": "00000000000000000000000000000010",
            "NAME": "hello",
            "DIGITS": "0101 "
          },
          "attributes": { "src": "adder.v:3.14-3.19" },
          "port_directions": { "A": "input", "B": "input", "Y": "output" },
          "connections": { "A": [ 2, 3 ], "B": [ "1", "x" ], "Y": [ 4, 5 ] }
        }
      },
      "netnames": {
        "a": { "hide_name": 0, "bits": [ 2, 3 ], "attributes": { "src": "adder.v:1.20-1.21" } },
        "y": { "hide_name": 0, "bits": [ 4, 5, "0" ], "attributes": { "init": "0x1" } },
        "$tmp": { "hide_name": 1, "bits": [ 9 ], "attributes": {} }
      }
    }
  }
}"#;

#[test]
fn reads_a_module() {
    let design = read(ADDER, None).unwrap();
    let module = design.top();
    assert_eq!(module.name, "adder");
    // Bit IDs 2, 3, 4, 5 and 9 become wires 0 to 4.
    assert_eq!(module.wire_count, 5);

    assert_eq!(module.ports.len(), 2);
    assert_eq!(
        (module.ports[0].name.as_str(), module.ports[0].dir),
        ("a", Dir::In)
    );
    assert_eq!(module.ports[0].bits, [BitRef::Wire(0), BitRef::Wire(1)]);
    assert_eq!(module.ports[1].dir, Dir::Out);
    assert_eq!(
        module.ports[1].bits,
        [BitRef::Wire(2), BitRef::Wire(3), BitRef::Const(Bit::Zero)]
    );

    let cell = &module.instances[0];
    assert_eq!(cell.kind, "$add");
    assert!(!cell.public);
    assert_eq!(cell.src.as_deref(), Some("adder.v:3.14-3.19"));
    assert_eq!(cell.params["A_WIDTH"], Param::Bits(Value::from_u64(32, 2)));
    assert_eq!(cell.params["NAME"], Param::Str("hello".into()));
    // Text that looks like binary digits is written with a trailing space.
    assert_eq!(cell.params["DIGITS"], Param::Str("0101".into()));
    let b = cell.conns.iter().find(|conn| conn.port == "B").unwrap();
    assert_eq!(b.dir, Some(Dir::In));
    assert_eq!(b.bits, [BitRef::Const(Bit::One), BitRef::Const(Bit::X)]);
    let y = cell.conns.iter().find(|conn| conn.port == "Y").unwrap();
    assert_eq!(
        (y.dir, &y.bits[..]),
        (Some(Dir::Out), &[BitRef::Wire(2), BitRef::Wire(3)][..])
    );

    assert_eq!(module.nets.len(), 3);
    assert!(module.nets[0].public);
    assert_eq!(module.nets[0].src.as_deref(), Some("adder.v:1.20-1.21"));
    assert_eq!(module.nets[1].init, Value::from_binary_str("0x1"));
    assert!(!module.nets[2].public);
    assert_eq!(module.nets[2].bits, [BitRef::Wire(4)]);
}

#[test]
fn elaborates_what_it_reads() {
    let netlist = creda_core::elab::elaborate(&read(ADDER, None).unwrap()).unwrap();
    assert_eq!(netlist.cells.len(), 1);
    assert_eq!(netlist.cells[0].kind, creda_core::cell::CellKind::Add);
    assert_eq!(netlist.ports[1].width, 3);
}

fn modules(names: &[(&str, &str)]) -> String {
    let body: Vec<String> = names
        .iter()
        .map(|(name, attributes)| format!(r#""{name}": {{ "attributes": {{ {attributes} }} }}"#))
        .collect();
    format!(r#"{{ "modules": {{ {} }} }}"#, body.join(", "))
}

#[test]
fn chooses_the_top_module() {
    let two = modules(&[("a", ""), ("b", "")]);
    assert!(matches!(read(&two, None), Err(ReadError::NoTop(_))));
    assert_eq!(read(&two, Some("b")).unwrap().top().name, "b");
    assert!(matches!(read(&two, Some("c")), Err(ReadError::NoTop(_))));

    let marked = modules(&[("a", ""), ("b", r#""top": "1""#)]);
    assert_eq!(read(&marked, None).unwrap().top().name, "b");
    assert_eq!(read(&marked, Some("a")).unwrap().top().name, "a");

    assert_eq!(
        read(&modules(&[("only", "")]), None).unwrap().top().name,
        "only"
    );
    assert!(matches!(
        read(&modules(&[]), None),
        Err(ReadError::NoTop(_))
    ));
}

#[test]
fn leaves_out_blackboxes() {
    let text = modules(&[("top", r#""top": "1""#), ("box", r#""blackbox": "1""#)]);
    let design = read(&text, None).unwrap();
    assert_eq!(design.modules.len(), 1);
    assert!(design.module("box").is_none());
}

#[test]
fn refuses_what_it_cannot_represent() {
    assert!(matches!(read("not json", None), Err(ReadError::Json(_))));
    assert!(matches!(
        read(r#"{ "no_modules": 1 }"#, None),
        Err(ReadError::Json(_))
    ));

    let memory = r#"{ "modules": { "m": { "memories": { "ram": {} } } } }"#;
    let error = read(memory, None).unwrap_err().to_string();
    assert!(
        error.contains("memory `ram`") && error.contains("scripts/elab.ys"),
        "{error}"
    );

    let bad_bit = r#"{ "modules": { "m": { "netnames": { "n": { "bits": [ "q" ] } } } } }"#;
    let error = read(bad_bit, None).unwrap_err().to_string();
    assert!(
        error.contains("net `n`") && error.contains("`q`"),
        "{error}"
    );

    let bad_dir =
        r#"{ "modules": { "m": { "ports": { "p": { "direction": "sideways", "bits": [] } } } } }"#;
    let error = read(bad_dir, None).unwrap_err().to_string();
    assert!(
        error.contains("port `p`") && error.contains("sideways"),
        "{error}"
    );
}
