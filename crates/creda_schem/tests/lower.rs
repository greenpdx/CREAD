//! Lowering schematics to the netlist and simulating the result.

use std::collections::BTreeMap;

use creda_core::elab::elaborate;
use creda_core::netlist::Netlist;
use creda_core::{Bit, Value};
use creda_schem::file::read_module;
use creda_schem::{Project, lower};
use creda_sim::{Engine, Options, Sim};

fn project(top: &str, modules: &[&str]) -> Project {
    let modules: BTreeMap<String, _> = modules
        .iter()
        .map(|text| {
            let module = read_module(text).unwrap();
            (module.name.clone(), module)
        })
        .collect();
    Project {
        name: "test".into(),
        top: top.into(),
        modules,
    }
}

struct Bench {
    netlist: Netlist,
    sim: Sim,
}

impl Bench {
    fn new(project: &Project) -> Bench {
        let netlist = elaborate(&lower(project).unwrap()).unwrap();
        let sim = Sim::new(
            &netlist,
            Options {
                engine: Engine::Fast,
                ..Options::default()
            },
        )
        .unwrap();
        Bench { netlist, sim }
    }

    fn set(&mut self, port: &str, value: u64) {
        let port = self
            .netlist
            .ports
            .iter()
            .find(|each| each.name == port)
            .unwrap();
        self.sim
            .poke(port.signal.unwrap(), Value::from_u64(port.width, value));
        self.sim.settle().unwrap();
    }

    /// The value of a port or net, or `None` if any bit is unknown.
    fn get(&self, name: &str) -> Option<u64> {
        let net = self
            .netlist
            .nets
            .iter()
            .find(|net| net.name == name)
            .unwrap();
        self.sim.read(&net.parts).to_u64()
    }

    fn clock(&mut self) {
        self.set("clk", 1);
        self.set("clk", 0);
    }
}

const COUNTER: &str = r#"Module(
  name: "counter",
  params: [Param(name: "WIDTH", default: 8)],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_rst", name: "rst", dir: In, width: 1),
    Port(id: "p_en", name: "en", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: "WIDTH"),
    Port(id: "p_wrap", name: "wrap", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_one", name: "one", of: "const", params: {"WIDTH": "WIDTH", "VALUE": 1}, conn: {"Y": "n_one"}),
    Inst(id: "u_inc", name: "inc", of: "add", params: {"WIDTH": "WIDTH"}, conn: {"A": "p_q", "B": "n_one", "Y": "n_next"}),
    Inst(id: "u_reg", name: "count", of: "reg", params: {"WIDTH": "WIDTH"},
         conn: {"CLK": "p_clk", "D": "n_next", "EN": "p_en", "RST": "p_rst", "Q": "p_q"}),
    Inst(id: "u_all", name: "all_ones", of: "reduce_and", params: {"WIDTH": "WIDTH"}, conn: {"A": "p_q", "Y": "p_wrap"}),
  ],
  nets: [
    Net(id: "n_one", name: "one", width: "WIDTH"),
    Net(id: "n_next", name: "next", width: "WIDTH"),
  ],
)"#;

#[test]
fn a_counter_counts() {
    let mut bench = Bench::new(&project("counter", &[COUNTER]));
    bench.set("clk", 0);
    bench.set("en", 0);
    bench.set("rst", 1);
    assert_eq!(
        bench.get("q"),
        None,
        "unknown until the reset is clocked in"
    );
    bench.clock();
    assert_eq!((bench.get("q"), bench.get("wrap")), (Some(0), Some(0)));
    bench.set("rst", 0);
    bench.clock();
    assert_eq!(bench.get("q"), Some(0), "not enabled");
    bench.set("en", 1);
    for expected in 1..=255 {
        bench.clock();
        assert_eq!(bench.get("q"), Some(expected));
    }
    assert_eq!(bench.get("wrap"), Some(1));
    bench.clock();
    assert_eq!((bench.get("q"), bench.get("wrap")), (Some(0), Some(0)));
    // Reset wins over enable.
    bench.clock();
    bench.set("rst", 1);
    bench.clock();
    assert_eq!(bench.get("q"), Some(0));
}

/// `y = sel ? a - b : a + b`, the low half of that, whether the halves are
/// equal, and a register with neither enable nor reset.
const DATAPATH: &str = r#"Module(
  name: "datapath",
  params: [Param(name: "W", default: 8)],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_a", name: "a", dir: In, width: "W"),
    Port(id: "p_b", name: "b", dir: In, width: "W"),
    Port(id: "p_sel", name: "sel", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: "W"),
    Port(id: "p_low", name: "low", dir: Out, width: "W/2"),
    Port(id: "p_same", name: "same", dir: Out, width: 1),
    Port(id: "p_less", name: "less", dir: Out, width: 1),
    Port(id: "p_swap", name: "swapped", dir: Out, width: "W"),
    Port(id: "p_held", name: "held", dir: Out, width: "W"),
    Port(id: "p_inv", name: "inverted", dir: Out, width: "W"),
  ],
  instances: [
    Inst(id: "u_add", name: "sum", of: "add", params: {"WIDTH": "W"}, conn: {"A": "p_a", "B": "p_b", "Y": "n_sum"}),
    Inst(id: "u_sub", name: "difference", of: "sub", params: {"WIDTH": "W"}, conn: {"A": "p_a", "B": "p_b", "Y": "n_diff"}),
    Inst(id: "u_mux", name: "choose", of: "mux2", params: {"WIDTH": "W"}, conn: {"A": "n_sum", "B": "n_diff", "S": "p_sel", "Y": "p_y"}),
    Inst(id: "u_lo", name: "low_half", of: "slice", params: {"IN_WIDTH": "W", "WIDTH": "W/2"}, conn: {"A": "p_y", "Y": "p_low"}),
    Inst(id: "u_hi", name: "high_half", of: "slice", params: {"IN_WIDTH": "W", "OFFSET": "W/2", "WIDTH": "W/2"}, conn: {"A": "p_y", "Y": "n_high"}),
    Inst(id: "u_eq", name: "halves", of: "eq", params: {"WIDTH": "W/2"}, conn: {"A": "p_low", "B": "n_high", "Y": "p_same"}),
    Inst(id: "u_lt", name: "compare", of: "lt", params: {"WIDTH": "W", "SIGNED": 1}, conn: {"A": "p_a", "B": "p_b", "Y": "p_less"}),
    Inst(id: "u_join", name: "swap", of: "join", params: {"LOW_WIDTH": "W/2", "HIGH_WIDTH": "W/2"}, conn: {"LOW": "n_high", "HIGH": "p_low", "Y": "p_swap"}),
    Inst(id: "u_reg", name: "hold", of: "reg", params: {"WIDTH": "W"}, conn: {"CLK": "p_clk", "D": "p_y", "Q": "p_held"}),
    Inst(id: "u_not", name: "invert", of: "not", params: {"WIDTH": "W"}, conn: {"A": "p_held", "Y": "p_inv"}),
  ],
  nets: [
    Net(id: "n_sum", name: "sum", width: "W"),
    Net(id: "n_diff", name: "diff", width: "W"),
    Net(id: "n_high", name: "high", width: "W/2"),
  ],
)"#;

#[test]
fn the_starter_blocks_compute() {
    let mut bench = Bench::new(&project("datapath", &[DATAPATH]));
    bench.set("clk", 0);
    bench.set("a", 0x3c);
    bench.set("b", 0x0f);
    bench.set("sel", 0);
    assert_eq!(bench.get("y"), Some(0x4b));
    assert_eq!(
        (bench.get("low"), bench.get("high")),
        (Some(0xb), Some(0x4))
    );
    assert_eq!(
        (bench.get("same"), bench.get("swapped")),
        (Some(0), Some(0xb4))
    );
    bench.set("sel", 1);
    assert_eq!((bench.get("y"), bench.get("same")), (Some(0x2d), Some(0)));
    bench.set("a", 0x44);
    bench.set("b", 0x00);
    assert_eq!((bench.get("y"), bench.get("same")), (Some(0x44), Some(1)));
    // Signed: 0x80 is -128, which is less than 1.
    bench.set("a", 0x80);
    bench.set("b", 0x01);
    assert_eq!(bench.get("less"), Some(1));
    bench.set("a", 0x01);
    bench.set("b", 0x80);
    assert_eq!(bench.get("less"), Some(0));
    // The plain register takes its input on every clock.
    assert_eq!(bench.get("held"), None);
    bench.clock();
    assert_eq!(
        (bench.get("held"), bench.get("inverted")),
        (Some(0x81), Some(0x7e))
    );
}

/// A module used twice at two widths.
const WRAPPER: &str = r#"Module(
  name: "wrapper",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 8),
    Port(id: "p_n8", name: "n8", dir: Out, width: 8),
    Port(id: "p_n4", name: "n4", dir: Out, width: 4),
  ],
  instances: [
    Inst(id: "u_w", name: "wide", of: "inverter", conn: {"x": "p_a", "y": "p_n8"}),
    Inst(id: "u_n", name: "narrow", of: "inverter", params: {"W": 4}, conn: {"x": "n_low", "y": "p_n4"}),
    Inst(id: "u_s", name: "low", of: "slice", params: {"IN_WIDTH": 8, "WIDTH": 4}, conn: {"A": "p_a", "Y": "n_low"}),
  ],
  nets: [Net(id: "n_low", name: "low", width: 4)],
)"#;

const INVERTER: &str = r#"Module(
  name: "inverter",
  params: [Param(name: "W", default: 8)],
  ports: [
    Port(id: "p_x", name: "x", dir: In, width: "W"),
    Port(id: "p_y", name: "y", dir: Out, width: "W"),
  ],
  instances: [Inst(id: "u_i", name: "inv", of: "not", params: {"WIDTH": "W"}, conn: {"A": "p_x", "Y": "p_y"})],
)"#;

#[test]
fn a_module_is_lowered_once_per_set_of_parameters() {
    let project = project("wrapper", &[WRAPPER, INVERTER]);
    let design = lower(&project).unwrap();
    let names: Vec<&str> = design
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    assert_eq!(names, ["inverter", "inverter#(W=4)", "wrapper"]);
    assert_eq!(design.top().name, "wrapper");

    let mut bench = Bench::new(&project);
    bench.set("a", 0xa5);
    assert_eq!((bench.get("n8"), bench.get("n4")), (Some(0x5a), Some(0xa)));
    // Nets inside an instance are named by its path.
    assert_eq!(bench.get("narrow.x"), Some(0x5));
}

#[test]
fn what_cannot_be_a_circuit_is_refused() {
    let refuse =
        |top: &str, modules: &[&str]| lower(&project(top, modules)).unwrap_err().to_string();
    let counter = |from: &str, to: &str| {
        assert!(COUNTER.contains(from), "{from}");
        refuse("counter", &[&COUNTER.replace(from, to)])
    };

    assert_eq!(
        counter(
            r#"params: {"WIDTH": "WIDTH"}, conn: {"A": "p_q", "B": "n_one""#,
            r#"params: {"WIDTH": 4}, conn: {"A": "p_q", "B": "n_one""#
        ),
        "module `counter`: instance `inc`: pin `A` is 4 bits wide and `q` is 8"
    );
    assert_eq!(
        counter(r#""CLK": "p_clk", "#, ""),
        "module `counter`: instance `count`: input pin `CLK` is not connected"
    );
    assert_eq!(
        counter(r#"of: "reduce_and""#, r#"of: "reduce_nand""#),
        "module `counter`: instance `all_ones`: there is no block or module named `reduce_nand`"
    );
    assert_eq!(
        counter(r#""VALUE": 1}"#, r#""VALUE": 256}"#),
        "module `counter`: instance `one`: the value 256 does not fit in 8 bits"
    );
    assert_eq!(
        counter(r#""VALUE": 1}"#, r#""VALUE": 1, "DEPTH": 2}"#),
        "module `counter`: instance `one`: a `const` has no parameter `DEPTH`"
    );
    assert_eq!(
        counter(
            r#"conn: {"Y": "n_one"}"#,
            r#"conn: {"Y": "n_one", "Z": "n_one"}"#
        ),
        "module `counter`: instance `one`: a `const` has no pin `Z`"
    );
    assert_eq!(
        counter(
            r#"name: "q", dir: Out, width: "WIDTH""#,
            r#"name: "q", dir: Out, width: "WIDTH - 8""#
        ),
        "module `counter`: `q` has width 0; a width is from 1 to 1048576"
    );
    assert_eq!(
        counter(
            r#"name: "q", dir: Out, width: "WIDTH""#,
            r#"name: "q", dir: Out, width: "DEPTH""#
        ),
        "module `counter`: the width of `q`, `DEPTH`: `DEPTH` is not a parameter here"
    );
    assert_eq!(
        counter(
            r#"id: "n_next", name: "next""#,
            r#"id: "n_next", name: "one""#
        ),
        "module `counter`: the port or net name `one` is used more than once"
    );

    assert_eq!(
        refuse("missing", &[COUNTER]),
        "module `missing`: there is no module `missing` in the project"
    );
    let itself = INVERTER.replace(
        r#"of: "not", params: {"WIDTH": "W"}, conn: {"A": "p_x", "Y": "p_y"}"#,
        r#"of: "inverter", conn: {"x": "p_x", "y": "p_y"}"#,
    );
    assert_eq!(
        refuse("inverter", &[&itself]),
        "module `inverter`: the module contains an instance of itself"
    );
    assert_eq!(
        refuse(
            "wrapper",
            &[
                &WRAPPER.replace(r#"params: {"W": 4}"#, r#"params: {"X": 4}"#),
                INVERTER
            ]
        ),
        "module `wrapper`: module `inverter` has no parameter `X`"
    );
    assert_eq!(
        refuse(
            "wrapper",
            &[
                &WRAPPER.replace(
                    r#"conn: {"x": "p_a", "y": "p_n8"}"#,
                    r#"conn: {"y": "p_n8"}"#
                ),
                INVERTER
            ]
        ),
        "module `wrapper`: instance `wide`: input port `x` is not connected"
    );
}

#[test]
fn an_open_output_is_allowed() {
    let open = COUNTER.replace(
        r#"conn: {"A": "p_q", "Y": "p_wrap"}"#,
        r#"conn: {"A": "p_q"}"#,
    );
    let mut bench = Bench::new(&project("counter", &[&open]));
    bench.set("clk", 0);
    bench.set("rst", 1);
    bench.set("en", 0);
    bench.clock();
    assert_eq!(bench.get("q"), Some(0));
    // The port nothing drives now floats.
    let wrap = bench
        .netlist
        .nets
        .iter()
        .find(|net| net.name == "wrap")
        .unwrap();
    assert_eq!(bench.sim.read(&wrap.parts), Value::filled(1, Bit::Z));
}

/// An `add` written when its carry in and out came only with `CARRY`
/// set is read without the setting, which is gone: it always has them.
#[test]
fn an_add_with_the_old_carry_setting_is_read() {
    let text = r#"Module(
  name: "m",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 4),
    Port(id: "p_cin", name: "cin", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 4),
    Port(id: "p_cout", name: "cout", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_add", name: "sum", of: "add", params: {"CARRY": 1, "WIDTH": 4}, conn: {"A": "p_a", "B": "p_a", "CIN": "p_cin", "COUT": "p_cout", "Y": "p_y"}),
  ],
)
"#;
    let module = creda_schem::file::read_module(text).unwrap();
    let params: Vec<&str> = module.instances[0]
        .params
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(params, ["WIDTH"]);
}
