//! The event engine on small hand built designs.

use std::collections::BTreeMap;

use creda_core::elab::elaborate;
use creda_core::ir::{BitRef, Conn, Design, Dir, Instance, Module, Net, Param, Port};
use creda_core::netlist::Netlist;
use creda_core::{Bit, Value};
use creda_sim::{Delay, Engine, Options, PowerUp, Sim, SimError};

fn w(range: std::ops::Range<u32>) -> Vec<BitRef> {
    range.map(BitRef::Wire).collect()
}

fn num(number: u32) -> Param {
    Param::Bits(Value::from_u64(32, number.into()))
}

fn cell(
    name: &str,
    kind: &str,
    params: &[(&str, u32)],
    conns: Vec<(&str, Dir, Vec<BitRef>)>,
) -> Instance {
    Instance {
        name: name.into(),
        kind: kind.into(),
        public: true,
        params: params
            .iter()
            .map(|&(name, value)| (name.to_owned(), num(value)))
            .collect::<BTreeMap<_, _>>(),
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

/// A one bit inverter from wire `a` to wire `y`.
fn not(name: &str, a: u32, y: u32) -> Instance {
    let params = [("A_SIGNED", 0), ("A_WIDTH", 1), ("Y_WIDTH", 1)];
    cell(
        name,
        "$not",
        &params,
        vec![("A", Dir::In, w(a..a + 1)), ("Y", Dir::Out, w(y..y + 1))],
    )
}

/// A one bit gate with two inputs.
fn gate(name: &str, kind: &str, a: u32, b: u32, y: u32) -> Instance {
    let params = [
        ("A_SIGNED", 0),
        ("B_SIGNED", 0),
        ("A_WIDTH", 1),
        ("B_WIDTH", 1),
        ("Y_WIDTH", 1),
    ];
    let conns = vec![
        ("A", Dir::In, w(a..a + 1)),
        ("B", Dir::In, w(b..b + 1)),
        ("Y", Dir::Out, w(y..y + 1)),
    ];
    cell(name, kind, &params, conns)
}

/// A one bit rising edge flop.
fn dff(name: &str, clk: u32, d: u32, q: u32) -> Instance {
    let conns = vec![
        ("CLK", Dir::In, w(clk..clk + 1)),
        ("D", Dir::In, w(d..d + 1)),
        ("Q", Dir::Out, w(q..q + 1)),
    ];
    cell(name, "$dff", &[("WIDTH", 1), ("CLK_POLARITY", 1)], conns)
}

/// A design whose wires `0..inputs.len()` are one bit inputs and where
/// every wire is also a net named `n<wire>`.
fn build(inputs: &[&str], wire_count: u32, instances: Vec<Instance>) -> Netlist {
    let ports = inputs
        .iter()
        .enumerate()
        .map(|(wire, name)| Port {
            name: (*name).into(),
            dir: Dir::In,
            bits: w(wire as u32..wire as u32 + 1),
        })
        .collect();
    let nets = (0..wire_count)
        .map(|wire| Net {
            name: format!("n{wire}"),
            bits: w(wire..wire + 1),
            public: true,
            init: None,
            src: None,
        })
        .collect();
    let top = Module {
        name: "top".into(),
        wire_count,
        ports,
        nets,
        instances,
    };
    elaborate(&Design {
        modules: vec![top],
        top: 0,
    })
    .unwrap()
}

struct Bench {
    netlist: Netlist,
    sim: Sim,
}

impl Bench {
    fn new(netlist: Netlist, options: Options) -> Bench {
        let sim = Sim::new(&netlist, options).unwrap();
        Bench { netlist, sim }
    }

    fn poke(&mut self, port: &str, bit: char) {
        let port = self
            .netlist
            .ports
            .iter()
            .find(|each| each.name == port)
            .unwrap();
        self.sim.poke(
            port.signal.unwrap(),
            Value::from_bits([Bit::from_char(bit).unwrap()]),
        );
    }

    /// Wire `n<wire>` as a character.
    fn wire(&self, wire: u32) -> char {
        let net = self
            .netlist
            .nets
            .iter()
            .find(|net| net.name == format!("n{wire}"))
            .unwrap();
        self.sim.read(&net.parts).bit(0).to_char()
    }

    fn settle(&mut self) {
        self.sim.settle().unwrap();
    }

    /// A full clock cycle on `port`, ending low.
    fn clock(&mut self, port: &str) {
        self.poke(port, '1');
        self.settle();
        self.poke(port, '0');
        self.settle();
    }
}

#[test]
fn logic_follows_its_inputs() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        logic_follows_its_inputs_on(engine);
    }
}

fn logic_follows_its_inputs_on(engine: Engine) {
    // a -> not -> not -> not
    let netlist = build(
        &["a"],
        4,
        vec![not("n1", 0, 1), not("n2", 1, 2), not("n3", 2, 3)],
    );
    let mut bench = Bench::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    bench.settle();
    assert_eq!(
        [bench.wire(1), bench.wire(2), bench.wire(3)],
        ['x', 'x', 'x']
    );
    bench.poke("a", '0');
    bench.settle();
    assert_eq!(
        [bench.wire(1), bench.wire(2), bench.wire(3)],
        ['1', '0', '1']
    );
    bench.poke("a", '1');
    bench.settle();
    assert_eq!(
        [bench.wire(1), bench.wire(2), bench.wire(3)],
        ['0', '1', '0']
    );
    assert!(bench.sim.is_quiet());
}

#[test]
fn flops_in_series_shift_one_stage_per_edge() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        flops_in_series_shift_one_stage_per_edge_on(engine);
    }
}

fn flops_in_series_shift_one_stage_per_edge_on(engine: Engine) {
    // d -> f1 -> f2 -> f3, all on one clock.
    let netlist = build(
        &["clk", "d"],
        5,
        vec![dff("f3", 0, 3, 4), dff("f1", 0, 1, 2), dff("f2", 0, 2, 3)],
    );
    let mut bench = Bench::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    bench.poke("clk", '0');
    bench.poke("d", '1');
    bench.settle();
    let stages = |bench: &Bench| [bench.wire(2), bench.wire(3), bench.wire(4)];
    assert_eq!(stages(&bench), ['x', 'x', 'x']);
    bench.clock("clk");
    assert_eq!(stages(&bench), ['1', 'x', 'x']);
    bench.poke("d", '0');
    bench.clock("clk");
    assert_eq!(stages(&bench), ['0', '1', 'x']);
    bench.clock("clk");
    assert_eq!(stages(&bench), ['0', '0', '1']);
}

#[test]
fn a_gated_clock_still_captures_data_from_before_the_edge() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        a_gated_clock_still_captures_data_from_before_the_edge_on(engine);
    }
}

fn a_gated_clock_still_captures_data_from_before_the_edge_on(engine: Engine) {
    // f1 is on clk. f2 is on (clk AND en) and takes f1's output. On one
    // edge f2 must get the value f1 held before it, as in Verilog.
    let cells = vec![
        gate("g", "$and", 0, 1, 3),
        dff("f1", 0, 2, 4),
        dff("f2", 3, 4, 5),
    ];
    let netlist = build(&["clk", "en", "d"], 6, cells);
    let mut bench = Bench::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    for (port, bit) in [("clk", '0'), ("en", '1'), ("d", '1')] {
        bench.poke(port, bit);
    }
    bench.settle();
    bench.clock("clk");
    assert_eq!([bench.wire(4), bench.wire(5)], ['1', 'x']);
    bench.poke("d", '0');
    bench.clock("clk");
    assert_eq!([bench.wire(4), bench.wire(5)], ['0', '1']);
    // With the gate closed f2 holds.
    bench.poke("en", '0');
    bench.settle();
    bench.clock("clk");
    assert_eq!([bench.wire(4), bench.wire(5)], ['0', '1']);
}

#[test]
fn power_up_is_unknown_or_zero() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        power_up_is_unknown_or_zero_on(engine);
    }
}

fn power_up_is_unknown_or_zero_on(engine: Engine) {
    // A toggle flop: q -> not -> d.
    let toggle = || build(&["clk"], 3, vec![not("inv", 1, 2), dff("f", 0, 2, 1)]);

    let mut bench = Bench::new(
        toggle(),
        Options {
            engine,
            ..Options::default()
        },
    );
    bench.poke("clk", '0');
    bench.settle();
    bench.clock("clk");
    // With no reset the flop never leaves X.
    assert_eq!(bench.wire(1), 'x');

    let mut bench = Bench::new(
        toggle(),
        Options {
            power_up: PowerUp::Zero,
            ..Options::default()
        },
    );
    bench.poke("clk", '0');
    bench.settle();
    assert_eq!(bench.wire(1), '0');
    bench.clock("clk");
    assert_eq!(bench.wire(1), '1');
    bench.clock("clk");
    assert_eq!(bench.wire(1), '0');
}

#[test]
fn a_latch_from_gates_settles() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        a_latch_from_gates_settles_on(engine);
    }
}

fn a_latch_from_gates_settles_on(engine: Engine) {
    // q = ~(r | qn), qn = ~(s | q)
    let cells = vec![
        gate("o1", "$or", 1, 3, 4),
        not("i1", 4, 2),
        gate("o2", "$or", 0, 2, 5),
        not("i2", 5, 3),
    ];
    let netlist = build(&["s", "r"], 6, cells);
    let mut bench = Bench::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    let state = |bench: &Bench| [bench.wire(2), bench.wire(3)];
    bench.poke("s", '0');
    bench.poke("r", '0');
    bench.settle();
    assert_eq!(state(&bench), ['x', 'x']);
    bench.poke("s", '1');
    bench.settle();
    assert_eq!(state(&bench), ['1', '0']);
    bench.poke("s", '0');
    bench.settle();
    assert_eq!(state(&bench), ['1', '0']);
    bench.poke("r", '1');
    bench.settle();
    assert_eq!(state(&bench), ['0', '1']);
}

/// `en ? n<a> : z` onto wire `y`, as a mux with a constant Z input.
fn tristate(name: &str, a: u32, en: u32, y: u32) -> Instance {
    let conns = vec![
        ("A", Dir::In, vec![BitRef::Const(Bit::Z)]),
        ("B", Dir::In, w(a..a + 1)),
        ("S", Dir::In, w(en..en + 1)),
        ("Y", Dir::Out, w(y..y + 1)),
    ];
    cell(name, "$mux", &[("WIDTH", 1)], conns)
}

#[test]
fn two_drivers_share_a_wire() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        two_drivers_share_a_wire_on(engine);
    }
}

fn two_drivers_share_a_wire_on(engine: Engine) {
    let netlist = build(
        &["a", "b", "ea", "eb"],
        5,
        vec![tristate("da", 0, 2, 4), tristate("db", 1, 3, 4)],
    );
    assert_eq!(netlist.multi_driven_bits, 1);
    let mut bench = Bench::new(
        netlist,
        Options {
            engine,
            ..Options::default()
        },
    );
    let mut bus = |a, b, ea, eb| {
        for (port, bit) in [("a", a), ("b", b), ("ea", ea), ("eb", eb)] {
            bench.poke(port, bit);
        }
        bench.settle();
        bench.wire(4)
    };
    assert_eq!(bus('1', '0', '0', '0'), 'z');
    assert_eq!(bus('1', '0', '1', '0'), '1');
    assert_eq!(bus('1', '0', '0', '1'), '0');
    assert_eq!(bus('1', '0', '1', '1'), 'x');
    assert_eq!(bus('1', '1', '1', '1'), '1');
}

fn ring() -> Netlist {
    // en -> and -> not -> not -> not -> back into the and: an oscillator
    // when en is 1.
    let cells = vec![
        gate("g", "$and", 0, 4, 1),
        not("n1", 1, 2),
        not("n2", 2, 3),
        not("n3", 3, 4),
    ];
    build(&["en"], 5, cells)
}

#[test]
fn a_ring_with_no_delay_is_reported() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        a_ring_with_no_delay_is_reported_on(engine);
    }
}

fn a_ring_with_no_delay_is_reported_on(engine: Engine) {
    let mut bench = Bench::new(
        ring(),
        Options {
            engine,
            ..Options::default()
        },
    );
    bench.poke("en", '0');
    bench.settle();
    assert_eq!(bench.wire(4), '1');
    bench.poke("en", '1');
    let error = bench.sim.settle().unwrap_err();
    assert!(matches!(&error, SimError::Oscillation { time: 0, cells } if !cells.is_empty()));
    assert!(error.to_string().contains("does not settle"));
}

#[test]
fn unit_delay_shows_depth_and_lets_a_ring_run() {
    let options = Options {
        delay: Delay::Unit,
        ..Options::default()
    };
    let mut bench = Bench::new(ring(), options);
    bench.poke("en", '0');
    bench.sim.advance(10).unwrap();
    assert_eq!(bench.wire(4), '1');
    assert!(bench.sim.is_quiet());

    // Opening the gate at time 10: each cell answers one unit later.
    bench.poke("en", '1');
    let mut seen = String::new();
    for time in 11..=22 {
        bench.sim.advance(time).unwrap();
        seen.push(bench.wire(4));
    }
    // Four cells in the loop: the output flips every four units.
    assert_eq!(seen, "111000011110");
    assert_eq!(bench.sim.time(), 22);
    assert!(!bench.sim.is_quiet());
}

#[test]
fn the_level_engine_has_no_delay_model() {
    let options = Options {
        engine: Engine::Level,
        delay: Delay::Unit,
        ..Options::default()
    };
    let error = Sim::new(&ring(), options).err().unwrap();
    assert!(matches!(error, SimError::Unsupported(_)));
}

#[test]
fn a_divided_clock_sees_the_settled_result_of_its_parent_edge() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        // f1 divides clk by two. f3 is on clk and takes d. f2 is clocked
        // by f1's output and takes f3's output through two inverters, so
        // its data arrives through logic.
        let cells = vec![
            not("inv", 2, 3),
            dff("f1", 0, 3, 2),
            dff("f3", 0, 1, 4),
            not("a", 4, 5),
            not("b", 5, 6),
            dff("f2", 2, 6, 7),
        ];
        let netlist = build(&["clk", "d"], 8, cells);
        let options = Options {
            engine,
            power_up: PowerUp::Zero,
            ..Options::default()
        };
        let mut bench = Bench::new(netlist, options);
        bench.poke("clk", '0');
        bench.poke("d", '1');
        bench.settle();
        assert_eq!(
            [bench.wire(2), bench.wire(4), bench.wire(7)],
            ['0', '0', '0'],
            "{engine:?}"
        );
        // First edge: f1 rises, which clocks f2. f3 took d on the same
        // edge, and f2 sees that new value once the inverters settled.
        bench.clock("clk");
        assert_eq!(
            [bench.wire(2), bench.wire(4), bench.wire(7)],
            ['1', '1', '1'],
            "{engine:?}"
        );
        // Second edge: f1 falls, so f2 holds while f3 follows d.
        bench.poke("d", '0');
        bench.clock("clk");
        assert_eq!(
            [bench.wire(2), bench.wire(4), bench.wire(7)],
            ['0', '0', '1'],
            "{engine:?}"
        );
        bench.clock("clk");
        assert_eq!(
            [bench.wire(2), bench.wire(4), bench.wire(7)],
            ['1', '0', '0'],
            "{engine:?}"
        );
    }
}

#[test]
fn a_flop_starts_with_its_declared_value() {
    for engine in [Engine::Event, Engine::Level, Engine::Fast] {
        for (power_up, expected) in [(PowerUp::X, ['1', 'x']), (PowerUp::Zero, ['1', '0'])] {
            // Two flops that hold their values; only the first is given one.
            let design = |init: bool| {
                let ports = vec![Port {
                    name: "clk".into(),
                    dir: Dir::In,
                    bits: w(0..1),
                }];
                let net = |name: &str, wire: u32, init: Option<&str>| Net {
                    name: name.into(),
                    bits: w(wire..wire + 1),
                    public: true,
                    init: init.and_then(Value::from_binary_str),
                    src: None,
                };
                let nets = vec![net("n1", 1, init.then_some("1")), net("n2", 2, None)];
                let instances = vec![dff("f1", 0, 1, 1), dff("f2", 0, 2, 2)];
                let top = Module {
                    name: "top".into(),
                    wire_count: 3,
                    ports,
                    nets,
                    instances,
                };
                elaborate(&Design {
                    modules: vec![top],
                    top: 0,
                })
                .unwrap()
            };
            let options = Options {
                engine,
                power_up,
                ..Options::default()
            };
            let mut bench = Bench::new(design(true), options);
            bench.poke("clk", '0');
            bench.settle();
            assert_eq!(
                [bench.wire(1), bench.wire(2)],
                expected,
                "{engine:?} {power_up:?}"
            );
            bench.clock("clk");
            assert_eq!(
                [bench.wire(1), bench.wire(2)],
                expected,
                "{engine:?} {power_up:?}"
            );
        }
    }
}
