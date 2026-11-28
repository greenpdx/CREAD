//! The protocols of the library, whole: each put to work, a sender into
//! a receiver, a master and a slave, controllers on one bus, in CReda;
//! and the same, cycle by cycle, against the Verilog of
//! `tests/designs/everything` under Icarus. Run with `cargo xtask blocks`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use creda_live::Session;
use creda_schem::expr::Expr;
use creda_schem::file::read_project;
use creda_schem::model::{Dir, Instance, Module, Net, Port, Project};
use creda_sim::PowerUp;

/// The library, with a top of one's own.
fn with_top(top: Module) -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let mut modules: Vec<(String, String)> = std::fs::read_dir(dir.join("modules"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                read(path),
            )
        })
        .collect();
    modules.sort();
    let mut project = read_project(&read(dir.join("creda.toml")), &modules).unwrap();
    project.top = top.name.clone();
    project.modules.insert(top.name.clone(), top);
    project
}

/// An instance in a top: its name, what it is of, its parameters, and
/// its pins by the name of the port or net each is on.
type Placed = (
    &'static str,
    &'static str,
    Vec<(&'static str, u64)>,
    Vec<(&'static str, &'static str)>,
);

/// A top: its ports, nets, and instances, each as `(id, name, of,
/// params, connections by pin to a port's or net's name)`.
struct Top {
    name: &'static str,
    inputs: Vec<(&'static str, u32)>,
    outputs: Vec<(&'static str, u32)>,
    nets: Vec<(&'static str, u32)>,
    instances: Vec<Placed>,
    /// The same as Verilog, its body: the ports are as above.
    verilog: String,
}

impl Top {
    fn module(&self) -> Module {
        let id = |kind: char, name: &str| format!("{kind}_{}", name.replace('_', ""));
        let port = |(name, width): &(&str, u32), dir: Dir| Port {
            id: id('p', name),
            name: (*name).to_owned(),
            dir,
            width: Expr::Int(u64::from(*width)),
            side: Default::default(),
            show: Default::default(),
        };
        let mut module = Module {
            name: self.name.to_owned(),
            ..Module::default()
        };
        module
            .ports
            .extend(self.inputs.iter().map(|each| port(each, Dir::In)));
        module
            .ports
            .extend(self.outputs.iter().map(|each| port(each, Dir::Out)));
        module.nets = self
            .nets
            .iter()
            .map(|(name, width)| Net {
                id: id('n', name),
                name: (*name).to_owned(),
                width: Expr::Int(u64::from(*width)),
                note: String::new(),
            })
            .collect();
        let signal = |name: &str| {
            let port = self
                .inputs
                .iter()
                .chain(&self.outputs)
                .any(|(each, _)| *each == name);
            id(if port { 'p' } else { 'n' }, name)
        };
        for (name, of, params, conn) in &self.instances {
            module.instances.push(Instance {
                id: id('u', name),
                name: (*name).to_owned(),
                of: (*of).to_owned(),
                params: params
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), Expr::Int(*v)))
                    .collect(),
                conn: conn
                    .iter()
                    .map(|(pin, on)| ((*pin).to_owned(), signal(on)))
                    .collect(),
                note: String::new(),
            });
        }
        module
    }
}

/// Runs a top for as many cycles as `stimulus` has: in each, the inputs
/// it gives set (others kept), the clock risen, and every output read.
/// The same in CReda and under Icarus; the outputs of each cycle as one
/// line, the two runs' lines the same. Returns CReda's, by output.
fn run(top: &Top, stimulus: &[Vec<(&'static str, u64)>]) -> Vec<BTreeMap<&'static str, u64>> {
    let project = with_top(top.module());
    let mut session =
        Session::new(&project, PowerUp::X).unwrap_or_else(|error| panic!("{}: {error}", top.name));
    let mut ours = Vec::new();
    let mut values = Vec::new();
    for (name, _) in &top.inputs {
        session.set_text(name, "0").unwrap();
    }
    for step in stimulus {
        for (name, value) in step {
            session.set_text(name, &value.to_string()).unwrap();
        }
        session.set_text("clk", "1").unwrap();
        let mut line = String::new();
        let mut got = BTreeMap::new();
        for (name, _) in &top.outputs {
            let value = session.value_of(name).unwrap();
            write!(line, " {value}").unwrap();
            got.insert(*name, value.to_u64().unwrap_or(u64::MAX));
        }
        ours.push(line);
        values.push(got);
        session.set_text("clk", "0").unwrap();
    }

    // The same under Icarus.
    let mut bench = String::from("module tb;\n");
    for (name, width) in &top.inputs {
        writeln!(bench, "  reg [{}:0] {name} = 0;", width - 1).unwrap();
    }
    for (name, width) in &top.outputs {
        writeln!(bench, "  wire [{}:0] {name};", width - 1).unwrap();
    }
    let wiring: Vec<String> = top
        .inputs
        .iter()
        .chain(&top.outputs)
        .map(|(name, _)| format!(".{name}({name})"))
        .collect();
    writeln!(
        bench,
        "  {} dut({});\n  initial begin\n    #1;",
        top.name,
        wiring.join(", ")
    )
    .unwrap();
    let form = " %b".repeat(top.outputs.len());
    let shown: Vec<&str> = top.outputs.iter().map(|(name, _)| *name).collect();
    for step in stimulus {
        let sets: String = step
            .iter()
            .map(|(name, value)| format!(" {name} = {value};"))
            .collect();
        writeln!(
            bench,
            "   {sets} #1 clk = 1; #1 $display(\"{form}\", {}); clk = 0; #1;",
            shown.join(", ")
        )
        .unwrap();
    }
    bench.push_str("    $finish;\n  end\nendmodule\n");
    let ports: Vec<String> = top
        .inputs
        .iter()
        .map(|(name, width)| format!("input [{}:0] {name}", width - 1))
        .chain(
            top.outputs
                .iter()
                .map(|(name, width)| format!("output [{}:0] {name}", width - 1)),
        )
        .collect();
    let verilog = format!(
        "module {}({});\n{}\nendmodule\n",
        top.name,
        ports.join(", "),
        top.verilog
    );
    let library = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/designs/everything/everything.v"),
    )
    .unwrap();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("protocols_{}", top.name));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tb.v");
    std::fs::write(&file, format!("{library}\n{verilog}\n{bench}")).unwrap();
    let compiled = dir.join("tb.vvp");
    let built = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&compiled)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let output = Command::new("vvp")
        .arg("-n")
        .arg(&compiled)
        .output()
        .unwrap();
    let theirs: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.contains("$finish"))
        .map(str::to_owned)
        .collect();
    assert_eq!(theirs.len(), ours.len(), "{}", top.name);
    for (cycle, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
        assert_eq!(
            ours, theirs,
            "{} at cycle {cycle}: outputs {shown:?}",
            top.name
        );
    }
    values
}

/// SplitMix64: the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

// ---- P1: the UART ----

/// A sender into a receiver, the line flipped where `glitch` is 1; the
/// receiver's divider its own, to have its clock off the sender's.
fn uart_pair(name: &'static str, tx: [u64; 3], rx: [u64; 3]) -> Top {
    let params = |[divider, parity, stop]: [u64; 3]| {
        vec![("DIVIDER", divider), ("PARITY", parity), ("STOP", stop)]
    };
    let verilog = |[divider, parity, stop]: [u64; 3]| {
        format!("#(.DIVIDER({divider}), .PARITY({parity}), .STOP({stop}))")
    };
    Top {
        name,
        inputs: vec![
            ("clk", 1),
            ("rst", 1),
            ("start", 1),
            ("tx_byte", 8),
            ("glitch", 1),
            ("read", 1),
        ],
        outputs: vec![
            ("busy", 1),
            ("done", 1),
            ("data", 8),
            ("avail", 1),
            ("ready", 1),
            ("frame_err", 1),
            ("parity_err", 1),
            ("overrun", 1),
        ],
        nets: vec![("line", 1), ("wire", 1)],
        instances: vec![
            (
                "sender",
                "uart_tx",
                params(tx),
                vec![
                    ("clk", "clk"),
                    ("rst", "rst"),
                    ("start", "start"),
                    ("data_in", "tx_byte"),
                    ("tx", "line"),
                    ("busy", "busy"),
                    ("done", "done"),
                ],
            ),
            (
                "flip",
                "xor",
                vec![],
                vec![("A", "line"), ("B", "glitch"), ("Y", "wire")],
            ),
            (
                "receiver",
                "uart_rx",
                params(rx),
                vec![
                    ("clk", "clk"),
                    ("rst", "rst"),
                    ("rx", "wire"),
                    ("read", "read"),
                    ("data", "data"),
                    ("avail", "avail"),
                    ("ready", "ready"),
                    ("frame_err", "frame_err"),
                    ("parity_err", "parity_err"),
                    ("overrun", "overrun"),
                ],
            ),
        ],
        verilog: format!(
            "  wire line;\n  wire wire_ = line ^ glitch;\n  uart_tx {} sender(clk, rst, start, tx_byte, line, busy, done);\n  uart_rx {} receiver(clk, rst, wire_, read, data, avail, ready, frame_err, parity_err, overrun);",
            verilog(tx),
            verilog(rx)
        ),
    }
}

/// How long a frame is, in clock cycles.
fn frame([divider, parity, stop]: [u64; 3]) -> usize {
    ((1 + 8 + u64::from(parity != 0) + stop) * 16 * divider) as usize
}

/// Bytes sent one after another, each read as it comes; `flip` says, for
/// a byte, the bit of its frame (0 the start bit) to flip in the middle.
fn uart_stimulus(
    bytes: &[u8],
    setting: [u64; 3],
    flip: &dyn Fn(usize) -> Option<usize>,
    unread: bool,
) -> Vec<Vec<(&'static str, u64)>> {
    let mut steps: Vec<Vec<(&'static str, u64)>> =
        vec![vec![("rst", 1)], vec![("rst", 1)], vec![("rst", 0)]];
    let length = frame(setting);
    let bit = (16 * setting[0]) as usize;
    for (number, byte) in bytes.iter().enumerate() {
        steps.push(vec![
            ("start", 1),
            ("tx_byte", u64::from(*byte)),
            ("read", 0),
        ]);
        steps.push(vec![("start", 0)]);
        for cycle in 0..length + 4 * bit {
            let mut step = Vec::new();
            if let Some(which) = flip(number) {
                // A quarter of a bit either side of its middle, well in the bit.
                let middle = 2 + which * bit + bit / 2;
                if cycle + bit / 4 >= middle && cycle <= middle + bit / 4 {
                    step.push(("glitch", 1));
                } else if cycle == middle + bit / 4 + 1 {
                    step.push(("glitch", 0));
                }
            }
            if cycle == length + bit && !unread {
                step.push(("read", 1));
            } else if cycle == length + bit + 1 {
                step.push(("read", 0));
            }
            steps.push(step);
        }
    }
    steps
}

/// What the receiver gave, byte by byte: its data at each ready, and the
/// errors it said.
fn received(values: &[BTreeMap<&'static str, u64>]) -> (Vec<u64>, usize, usize, usize) {
    let data = values
        .iter()
        .filter(|each| each["ready"] == 1)
        .map(|each| each["data"])
        .collect();
    let count = |name: &str| values.iter().filter(|each| each[name] == 1).count();
    (
        data,
        count("frame_err"),
        count("parity_err"),
        count("overrun"),
    )
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn uart_sends_and_receives_every_setting() {
    let mut rng = Rng(3);
    let mut frames = 0;
    for divider in [1, 3] {
        for parity in [0, 1, 2] {
            for stop in [1, 2] {
                let setting = [divider, parity, stop];
                // Every byte at one setting; at the rest, some at random.
                let bytes: Vec<u8> = match setting {
                    [1, 1, 1] => (0..=255).collect(),
                    _ => (0..24).map(|_| rng.next() as u8).collect(),
                };
                let name: &'static str =
                    Box::leak(format!("uart_{divider}_{parity}_{stop}").into_boxed_str());
                let top = uart_pair(name, setting, setting);
                let values = run(&top, &uart_stimulus(&bytes, setting, &|_| None, false));
                let (data, framing, parities, overruns) = received(&values);
                let sent: Vec<u64> = bytes.iter().map(|byte| u64::from(*byte)).collect();
                assert_eq!(
                    (data, framing, parities, overruns),
                    (sent, 0, 0, 0),
                    "{name}"
                );
                frames += bytes.len();
            }
        }
    }
    println!(
        "uart: {frames} frames sent and received at twelve settings, the same as Verilog under Icarus"
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn uart_finds_its_errors_and_a_clock_off() {
    // The receiver's clock 3% slow: 33 cycles to its sender's 32.
    let bytes: Vec<u8> = vec![0x00, 0xff, 0x55, 0xaa, 0x0f, 0xf0];
    let top = uart_pair("uart_off", [32, 1, 1], [33, 1, 1]);
    let values = run(&top, &uart_stimulus(&bytes, [33, 1, 1], &|_| None, false));
    let (data, ..) = received(&values);
    assert_eq!(
        data,
        bytes
            .iter()
            .map(|byte| u64::from(*byte))
            .collect::<Vec<_>>(),
        "3% off"
    );
    // A data bit flipped: a parity error, each time. The stop bit flipped:
    // a framing error. Bytes not read: overruns.
    let setting = [2, 2, 1];
    let top = uart_pair("uart_errors", setting, setting);
    let flips = |number: usize| match number {
        0 => Some(3),
        1 => Some(10),
        _ => None,
    };
    let values = run(
        &top,
        &uart_stimulus(&[0x12, 0x34, 0x56, 0x78], setting, &flips, true),
    );
    let (data, framing, parities, overruns) = received(&values);
    assert_eq!(parities, 1, "the data bit flipped");
    assert_eq!(framing, 1, "the stop bit flipped");
    assert_eq!(
        data,
        [0x12 ^ 0x04, 0x56, 0x78],
        "the first with its bit flipped, the second lost to its frame"
    );
    // None is read: the first held, the third and the fourth each come
    // while it is.
    assert_eq!(overruns, 2, "each byte after the first held, unread");
    println!(
        "uart: a clock 3% off, a parity error, a framing error and an overrun, the same as Verilog under Icarus"
    );
}
