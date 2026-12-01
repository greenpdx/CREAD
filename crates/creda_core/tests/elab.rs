//! Elaboration and analysis on small hand built designs.

use std::collections::BTreeMap;

use creda_core::analyze::analyze;
use creda_core::cell::CellKind;
use creda_core::elab::{ElabError, elaborate};
use creda_core::ir::{BitRef, Conn, Design, Dir, Instance, Module, Net, Param, Port};
use creda_core::netlist::{Driver, Netlist, Part};
use creda_core::{Bit, Value};

/// Wires `from..to` as a connection, least significant first.
fn w(range: std::ops::Range<u32>) -> Vec<BitRef> {
    range.map(BitRef::Wire).collect()
}

fn port(name: &str, dir: Dir, bits: Vec<BitRef>) -> Port {
    Port {
        name: name.into(),
        dir,
        bits,
    }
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

fn cell(name: &str, kind: &str, conns: Vec<(&str, Dir, Vec<BitRef>)>) -> Instance {
    Instance {
        name: name.into(),
        kind: kind.into(),
        public: true,
        params: BTreeMap::new(),
        conns: conns
            .into_iter()
            .map(|(port, dir, bits)| Conn {
                port: port.into(),
                dir: Some(dir),
                bits,
            })
            .collect(),
        src: None,
    }
}

/// An instance of a module: connections carry no direction.
fn instance(name: &str, module: &str, conns: Vec<(&str, Vec<BitRef>)>) -> Instance {
    Instance {
        name: name.into(),
        kind: module.into(),
        public: true,
        params: BTreeMap::new(),
        conns: conns
            .into_iter()
            .map(|(port, bits)| Conn {
                port: port.into(),
                dir: None,
                bits,
            })
            .collect(),
        src: None,
    }
}

fn design(modules: Vec<Module>) -> Design {
    Design { modules, top: 0 }
}

fn count(netlist: &Netlist, kind: CellKind) -> usize {
    netlist
        .cells
        .iter()
        .filter(|cell| cell.kind == kind)
        .count()
}

fn cell_named<'a>(netlist: &'a Netlist, name: &str) -> &'a creda_core::netlist::Cell {
    netlist
        .cells
        .iter()
        .find(|cell| cell.name == name)
        .unwrap_or_else(|| panic!("no cell {name}"))
}

#[test]
fn whole_signals_connect_directly() {
    // a[4] -> $not -> y[4]
    let top = Module {
        name: "top".into(),
        wire_count: 8,
        ports: vec![port("a", Dir::In, w(0..4)), port("y", Dir::Out, w(4..8))],
        nets: vec![net("a", w(0..4)), net("y", w(4..8))],
        instances: vec![cell(
            "n",
            "$not",
            vec![("A", Dir::In, w(0..4)), ("Y", Dir::Out, w(4..8))],
        )],
    };
    let netlist = elaborate(&design(vec![top])).unwrap();
    assert_eq!(netlist.cells.len(), 1);
    let not = &netlist.cells[0];
    let a = netlist.ports[0].signal.unwrap();
    assert_eq!(not.input("A"), Some(a));
    assert_eq!(netlist.signal(a).driver, Driver::Input { port: 0 });
    let y = not.output("Y").unwrap();
    assert_eq!(
        netlist.ports[1].parts,
        vec![Part::Signal {
            signal: y,
            offset: 0,
            width: 4
        }]
    );
    assert_eq!(netlist.signal_name(y), "y");
    assert_eq!((netlist.undriven_bits, netlist.multi_driven_bits), (0, 0));
}

#[test]
fn partial_and_mixed_inputs_get_wiring() {
    // Two cells read a[3:2]; one reads {1'b1, a[0], b[1:0]}.
    let top = Module {
        name: "top".into(),
        wire_count: 12,
        ports: vec![port("a", Dir::In, w(0..4)), port("b", Dir::In, w(4..6))],
        nets: vec![],
        instances: vec![
            cell(
                "n1",
                "$not",
                vec![("A", Dir::In, w(2..4)), ("Y", Dir::Out, w(6..8))],
            ),
            cell(
                "n2",
                "$not",
                vec![("A", Dir::In, w(2..4)), ("Y", Dir::Out, w(8..10))],
            ),
            cell(
                "n3",
                "$reduce_or",
                vec![
                    (
                        "A",
                        Dir::In,
                        vec![
                            BitRef::Wire(4),
                            BitRef::Wire(5),
                            BitRef::Wire(0),
                            BitRef::Const(Bit::One),
                        ],
                    ),
                    ("Y", Dir::Out, w(10..11)),
                ],
            ),
        ],
    };
    let netlist = elaborate(&design(vec![top])).unwrap();

    // a[3:2] is sliced once and shared.
    let n1 = cell_named(&netlist, "n1");
    let n2 = cell_named(&netlist, "n2");
    assert_eq!(n1.input("A"), n2.input("A"));
    let slice = netlist
        .cells
        .iter()
        .find(|cell| cell.output("Y") == n1.input("A"))
        .unwrap();
    assert_eq!(slice.kind, CellKind::Slice);
    assert_eq!(slice.param_u64("OFFSET"), Some(2));
    assert_eq!(slice.param_u64("Y_WIDTH"), Some(2));
    assert_eq!(slice.input("A"), netlist.ports[0].signal);

    // The mixed input is joined from: b whole, a[0] sliced, a constant.
    let n3 = cell_named(&netlist, "n3");
    let join = netlist
        .cells
        .iter()
        .find(|cell| cell.output("Y") == n3.input("A"))
        .unwrap();
    assert_eq!(join.kind, CellKind::Join);
    assert_eq!(join.inputs.len(), 3);
    assert_eq!(join.inputs[0].signal, netlist.ports[1].signal.unwrap());
    assert_eq!(netlist.signal(join.inputs[1].signal).width, 1);
    assert_eq!(
        netlist.signal(join.inputs[2].signal).driver,
        Driver::Const(Value::from_u64(1, 1))
    );
    assert_eq!(netlist.signal(n3.input("A").unwrap()).width, 4);
    assert_eq!(count(&netlist, CellKind::Slice), 2);
    assert_eq!(count(&netlist, CellKind::Join), 1);
}

#[test]
fn undriven_bits_read_as_z_and_are_counted_once() {
    let reader = |name: &str, out: u32| {
        cell(
            name,
            "$not",
            vec![("A", Dir::In, w(0..2)), ("Y", Dir::Out, w(out..out + 2))],
        )
    };
    let top = Module {
        name: "top".into(),
        wire_count: 6,
        instances: vec![reader("n1", 2), reader("n2", 4)],
        ..Module::default()
    };
    let netlist = elaborate(&design(vec![top])).unwrap();
    assert_eq!(netlist.undriven_bits, 2);
    let input = netlist.cells[0].input("A").unwrap();
    assert_eq!(
        netlist.signal(input).driver,
        Driver::Const(Value::filled(2, Bit::Z))
    );
    assert_eq!(netlist.cells[1].input("A"), Some(input));
}

#[test]
fn several_drivers_are_resolved() {
    // Two cells drive the same 4 wires; a third reads them.
    let top = Module {
        name: "top".into(),
        wire_count: 12,
        ports: vec![port("a", Dir::In, w(0..4)), port("bus", Dir::Out, w(4..8))],
        nets: vec![],
        instances: vec![
            cell(
                "d1",
                "$not",
                vec![("A", Dir::In, w(0..4)), ("Y", Dir::Out, w(4..8))],
            ),
            cell(
                "d2",
                "$pos",
                vec![("A", Dir::In, w(0..4)), ("Y", Dir::Out, w(4..8))],
            ),
            cell(
                "r",
                "$not",
                vec![("A", Dir::In, w(4..8)), ("Y", Dir::Out, w(8..12))],
            ),
        ],
    };
    let netlist = elaborate(&design(vec![top])).unwrap();
    assert_eq!(netlist.multi_driven_bits, 4);
    assert_eq!(count(&netlist, CellKind::Resolve), 1);
    let resolve = netlist
        .cells
        .iter()
        .find(|cell| cell.kind == CellKind::Resolve)
        .unwrap();
    assert_eq!(
        resolve
            .inputs
            .iter()
            .map(|pin| pin.signal)
            .collect::<Vec<_>>(),
        vec![
            cell_named(&netlist, "d1").output("Y").unwrap(),
            cell_named(&netlist, "d2").output("Y").unwrap()
        ]
    );
    let resolved = resolve.output("Y").unwrap();
    assert_eq!(cell_named(&netlist, "r").input("A"), Some(resolved));
    assert_eq!(
        netlist.ports[1].parts,
        vec![Part::Signal {
            signal: resolved,
            offset: 0,
            width: 4
        }]
    );
}

/// `child(input [1:0] i, input [1:0] k, output [1:0] o, output [1:0] thru)`
/// with `o = i & k` and `thru = i`.
fn child() -> Module {
    Module {
        name: "child".into(),
        wire_count: 6,
        ports: vec![
            port("i", Dir::In, w(0..2)),
            port("k", Dir::In, w(2..4)),
            port("o", Dir::Out, w(4..6)),
            port("thru", Dir::Out, w(0..2)),
        ],
        nets: vec![net("i", w(0..2)), net("o", w(4..6))],
        instances: vec![cell(
            "and",
            "$and",
            vec![
                ("A", Dir::In, w(0..2)),
                ("B", Dir::In, w(2..4)),
                ("Y", Dir::Out, w(4..6)),
            ],
        )],
    }
}

#[test]
fn hierarchy_is_flattened() {
    let ones = vec![BitRef::Const(Bit::One); 2];
    let top = Module {
        name: "top".into(),
        wire_count: 8,
        ports: vec![
            port("a", Dir::In, w(0..2)),
            port("y", Dir::Out, w(2..4)),
            port("t", Dir::Out, w(4..6)),
        ],
        nets: vec![net("a", w(0..2))],
        instances: vec![instance(
            "u",
            "child",
            vec![
                ("i", w(0..2)),
                ("k", ones),
                ("o", w(2..4)),
                ("thru", w(4..6)),
            ],
        )],
    };
    let netlist = elaborate(&design(vec![top, child()])).unwrap();

    assert_eq!(netlist.name, "top");
    assert_eq!(netlist.cells.len(), 1);
    let and = &netlist.cells[0];
    assert_eq!(and.name, "u.and");
    let a = netlist.ports[0].signal.unwrap();
    assert_eq!(and.input("A"), Some(a));
    // The port tied to a constant in the parent is a constant inside.
    assert_eq!(
        netlist.signal(and.input("B").unwrap()).driver,
        Driver::Const(Value::from_u64(2, 3))
    );
    // The child's output reaches the top level port.
    let whole = |signal| {
        vec![Part::Signal {
            signal,
            offset: 0,
            width: 2,
        }]
    };
    assert_eq!(netlist.ports[1].parts, whole(and.output("Y").unwrap()));
    // A wire that passes straight through the child is the parent's wire.
    assert_eq!(netlist.ports[2].parts, whole(a));
    // Nets inside the child are named by instance path.
    let names: Vec<&str> = netlist.nets.iter().map(|net| net.name.as_str()).collect();
    assert_eq!(names, ["a", "u.i", "u.o"]);
    assert_eq!(netlist.nets[1].parts, whole(a));
    assert_eq!((netlist.undriven_bits, netlist.multi_driven_bits), (0, 0));
}

#[test]
fn elaboration_errors_name_the_problem() {
    let with = |instances: Vec<Instance>, extra: Vec<Module>| {
        let top = Module {
            name: "top".into(),
            wire_count: 8,
            instances,
            ..Module::default()
        };
        let mut modules = vec![top];
        modules.extend(extra);
        elaborate(&design(modules)).unwrap_err()
    };

    let error = with(vec![cell("c", "$nonsense", vec![])], vec![]);
    assert!(
        matches!(&error, ElabError::UnknownCell { cell, kind, .. } if cell == "c" && kind == "$nonsense")
    );

    let error = with(vec![cell("c", "$print", vec![])], vec![]);
    assert!(matches!(&error, ElabError::RejectedCell { kind, .. } if kind == "$print"));
    assert!(error.to_string().contains("only synthesizable Verilog"));

    let error = with(
        vec![instance("u", "child", vec![("nope", w(0..2))])],
        vec![child()],
    );
    assert!(matches!(&error, ElabError::NoSuchPort { port, .. } if port == "nope"));

    let error = with(
        vec![instance("u", "child", vec![("i", w(0..3))])],
        vec![child()],
    );
    assert_eq!(
        error,
        ElabError::PortWidth {
            instance: "u".into(),
            port: "i".into(),
            port_width: 2,
            connected: 3
        }
    );

    // No bits at all is a port left unconnected, as `.i()` is: not an
    // error.
    let top = Module {
        name: "top".into(),
        wire_count: 8,
        instances: vec![instance("u", "child", vec![("i", w(0..0))])],
        ..Module::default()
    };
    assert!(elaborate(&design(vec![top, child()])).is_ok());

    let mut no_dir = cell("c", "$not", vec![("A", Dir::In, w(0..1))]);
    no_dir.conns[0].dir = None;
    let error = with(vec![no_dir], vec![]);
    assert!(matches!(&error, ElabError::PortDirection { port, .. } if port == "A"));

    let top = Module {
        name: "top".into(),
        instances: vec![instance("me", "top", vec![])],
        ..Module::default()
    };
    assert_eq!(
        elaborate(&design(vec![top])).unwrap_err(),
        ElabError::RecursiveModule {
            module: "top".into()
        }
    );
}

fn flop(
    name: &str,
    clk: u32,
    d: std::ops::Range<u32>,
    q: std::ops::Range<u32>,
    rising: bool,
) -> Instance {
    let mut flop = cell(
        name,
        "$dff",
        vec![
            ("CLK", Dir::In, w(clk..clk + 1)),
            ("D", Dir::In, w(d)),
            ("Q", Dir::Out, w(q)),
        ],
    );
    flop.params.insert(
        "CLK_POLARITY".into(),
        Param::Bits(Value::from_u64(1, rising.into())),
    );
    flop
}

#[test]
fn levels_follow_the_logic() {
    // a -> n1 -> n2 -> n3, and a -> n4 beside them.
    let not = |name: &str, from: u32, to: u32| {
        cell(
            name,
            "$not",
            vec![
                ("A", Dir::In, w(from..from + 1)),
                ("Y", Dir::Out, w(to..to + 1)),
            ],
        )
    };
    let top = Module {
        name: "top".into(),
        wire_count: 5,
        ports: vec![port("a", Dir::In, w(0..1))],
        nets: vec![],
        instances: vec![
            not("n3", 2, 3),
            not("n1", 0, 1),
            not("n4", 0, 4),
            not("n2", 1, 2),
        ],
    };
    let netlist = elaborate(&design(vec![top])).unwrap();
    let analysis = analyze(&netlist);
    let level = |name: &str| {
        let index = netlist
            .cells
            .iter()
            .position(|cell| cell.name == name)
            .unwrap();
        analysis.level[index]
    };
    assert_eq!(
        [level("n1"), level("n2"), level("n3"), level("n4")],
        [Some(1), Some(2), Some(3), Some(1)]
    );
    assert_eq!(analysis.depth, 3);
    assert!(analysis.loops.is_empty());
    // n1..n3 are linked by combinational signals; n4 only shares an input.
    assert_eq!(analysis.partitions, vec![3, 1]);
}

#[test]
fn a_flop_breaks_a_loop_and_logic_alone_does_not() {
    let not = |name: &str, from: u32, to: u32| {
        cell(
            name,
            "$not",
            vec![
                ("A", Dir::In, w(from..from + 1)),
                ("Y", Dir::Out, w(to..to + 1)),
            ],
        )
    };

    // n1 -> n2 -> n1
    let ring = Module {
        name: "top".into(),
        wire_count: 2,
        instances: vec![not("n1", 0, 1), not("n2", 1, 0)],
        ..Module::default()
    };
    let analysis = analyze(&elaborate(&design(vec![ring])).unwrap());
    assert_eq!(analysis.loops.len(), 1);
    assert_eq!(analysis.loops[0].len(), 2);

    // n1 -> flop -> n1: a toggle flop, no loop. Two flops on opposite edges.
    let toggle = Module {
        name: "top".into(),
        wire_count: 4,
        ports: vec![port("clk", Dir::In, w(0..1))],
        nets: vec![],
        instances: vec![
            not("n1", 1, 2),
            flop("f", 0, 2..3, 1..2, true),
            flop("g", 0, 2..3, 3..4, false),
        ],
    };
    let netlist = elaborate(&design(vec![toggle])).unwrap();
    let analysis = analyze(&netlist);
    assert!(analysis.loops.is_empty());
    assert_eq!(analysis.depth, 1);
    assert_eq!(analysis.flop_bits, 2);
    assert_eq!(analysis.domains.len(), 2);
    assert!(analysis.domains.iter().all(|domain| domain.flops == 1));
    assert_eq!(netlist.signal_name(analysis.domains[0].clock), "clk");
    assert_ne!(analysis.domains[0].rising, analysis.domains[1].rising);
}

#[test]
fn a_memory_write_is_not_a_combinational_path() {
    // Read data goes through logic back to the write data of the same
    // memory, as in a register file. With an asynchronous read port only
    // the read address reaches the read data without a clock.
    let memory = |async_read: bool| {
        let mut memory = cell(
            "mem",
            "$mem_v2",
            vec![
                ("RD_ADDR", Dir::In, w(0..2)),
                ("WR_DATA", Dir::In, w(6..10)),
                ("RD_DATA", Dir::Out, w(2..6)),
            ],
        );
        let bits = |width, number| Param::Bits(Value::from_u64(width, number));
        memory.params.insert("RD_PORTS".into(), bits(32, 1));
        memory
            .params
            .insert("RD_CLK_ENABLE".into(), bits(1, (!async_read).into()));
        memory.params.insert("SIZE".into(), bits(32, 4));
        memory.params.insert("WIDTH".into(), bits(32, 4));
        Module {
            name: "top".into(),
            wire_count: 10,
            ports: vec![port("addr", Dir::In, w(0..2))],
            nets: vec![],
            instances: vec![
                memory,
                cell(
                    "inc",
                    "$not",
                    vec![("A", Dir::In, w(2..6)), ("Y", Dir::Out, w(6..10))],
                ),
            ],
        }
    };

    let analysis = analyze(&elaborate(&design(vec![memory(true)])).unwrap());
    assert!(analysis.loops.is_empty());
    assert_eq!(analysis.comb_cells, 2);
    assert_eq!(analysis.depth, 2);
    assert_eq!((analysis.memories, analysis.memory_bits), (1, 16));

    let analysis = analyze(&elaborate(&design(vec![memory(false)])).unwrap());
    assert_eq!(analysis.comb_cells, 1);
    assert_eq!(analysis.depth, 1);
}

#[test]
fn initial_values_move_from_nets_to_signals() {
    // A flop whose output is named by two nets: `q` over all four bits
    // gives the low two a value, and `top` names only the top bit.
    let mut q = net("q", w(1..5));
    q.init = Value::from_binary_str("xx10");
    let mut top_bit = net("top", w(4..5));
    top_bit.init = Value::from_binary_str("1");
    let top = Module {
        name: "top".into(),
        wire_count: 9,
        ports: vec![port("clk", Dir::In, w(0..1))],
        nets: vec![q, top_bit],
        instances: vec![flop("f", 0, 5..9, 1..5, true)],
    };
    let netlist = elaborate(&design(vec![top])).unwrap();
    let output = netlist.cells[0].output("Q").unwrap();
    assert_eq!(netlist.signal(output).init, Value::from_binary_str("1x10"));
    // A signal no net gives a value to has none.
    assert_eq!(netlist.signal(netlist.ports[0].signal.unwrap()).init, None);
}
