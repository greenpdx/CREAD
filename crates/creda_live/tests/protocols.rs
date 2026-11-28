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

// ---- P2: SPI ----

/// A mode of SPI and the order of the bits: `[CPOL, CPHA, LSB]`.
type Mode = [u64; 3];

/// A master into a slave in `mode`, the master's half of sclk `divider`
/// cycles; the slave on `clk`, or on `slow`, a clock of its own that the
/// stimulus turns.
fn spi_pair(name: &'static str, mode: Mode, divider: u64, slow: bool) -> Top {
    let [cpol, cpha, lsb] = mode;
    let slave_clock = if slow { "slow" } else { "clk" };
    Top {
        name,
        inputs: vec![
            ("clk", 1),
            ("slow", 1),
            ("rst", 1),
            ("start", 1),
            ("last", 1),
            ("send", 8),
            ("reply", 8),
        ],
        outputs: vec![
            ("sclk", 1),
            ("mosi", 1),
            ("miso", 1),
            ("cs_n", 1),
            ("busy", 1),
            ("done", 1),
            ("got", 8),
            ("slave_done", 1),
            ("slave_got", 8),
        ],
        nets: vec![],
        instances: vec![
            (
                "master",
                "spi_master",
                vec![
                    ("DIVIDER", divider),
                    ("CPOL", cpol),
                    ("CPHA", cpha),
                    ("LSB", lsb),
                ],
                vec![
                    ("clk", "clk"),
                    ("rst", "rst"),
                    ("start", "start"),
                    ("last", "last"),
                    ("data_in", "send"),
                    ("miso", "miso"),
                    ("sclk", "sclk"),
                    ("mosi", "mosi"),
                    ("cs_n", "cs_n"),
                    ("busy", "busy"),
                    ("done", "done"),
                    ("data_out", "got"),
                ],
            ),
            (
                "slave",
                "spi_slave",
                vec![("CPOL", cpol), ("CPHA", cpha), ("LSB", lsb)],
                vec![
                    ("clk", slave_clock),
                    ("rst", "rst"),
                    ("sclk", "sclk"),
                    ("cs_n", "cs_n"),
                    ("mosi", "mosi"),
                    ("data_in", "reply"),
                    ("miso", "miso"),
                    ("done", "slave_done"),
                    ("data_out", "slave_got"),
                ],
            ),
        ],
        verilog: format!(
            "  spi_master #(.DIVIDER({divider}), .CPOL({cpol}), .CPHA({cpha}), .LSB({lsb})) master(clk, rst, start, last, send, miso, sclk, mosi, cs_n, busy, done, got);\n  spi_slave #(.CPOL({cpol}), .CPHA({cpha}), .LSB({lsb})) slave({slave_clock}, rst, sclk, cs_n, mosi, reply, miso, slave_done, slave_got);"
        ),
    }
}

/// Bursts of bytes, each `(sent by the master, replied by the slave)`:
/// each byte started when the one before has had time to end, the last
/// of a burst with `last`; the slave's reply for a byte set in the middle
/// of the byte before, after it took that one and before it takes this.
fn spi_stimulus(
    bursts: &[Vec<(u8, u8)>],
    divider: u64,
    slow: bool,
) -> Vec<Vec<(&'static str, u64)>> {
    let half = divider as usize;
    let mut steps: Vec<Vec<(&'static str, u64)>> = vec![vec![("rst", 1)]; 6];
    steps.push(vec![("rst", 0)]);
    for burst in bursts {
        steps.push(vec![("reply", u64::from(burst[0].1))]);
        for (number, (send, _)) in burst.iter().enumerate() {
            let last = u64::from(number + 1 == burst.len());
            steps.push(vec![
                ("start", 1),
                ("last", last),
                ("send", u64::from(*send)),
            ]);
            steps.push(vec![("start", 0)]);
            for cycle in 0..18 * half + 6 {
                let mut step = Vec::new();
                if cycle == 8 * half
                    && let Some((_, reply)) = burst.get(number + 1)
                {
                    step.push(("reply", u64::from(*reply)));
                }
                steps.push(step);
            }
        }
        steps.extend(std::iter::repeat_with(Vec::new).take(4 * half));
    }
    if slow {
        // The slave's clock at half the master's, its edges between theirs.
        for (number, step) in steps.iter_mut().enumerate() {
            step.push(("slow", (number % 2) as u64));
        }
    }
    steps
}

/// The bytes on the wires, read from sclk, mosi and miso alone: a bit of
/// each at every edge that samples in `mode` while cs_n is low, eight to
/// a byte, in the order of the mode.
fn on_the_wires(
    values: &[BTreeMap<&'static str, u64>],
    [cpol, cpha, lsb]: Mode,
) -> Vec<(u64, u64)> {
    let mut bytes = Vec::new();
    let (mut mosi, mut miso, mut bits) = (0, 0, 0);
    for pair in values.windows(2) {
        let (before, now) = (&pair[0], &pair[1]);
        if now["cs_n"] == 1 {
            assert_eq!(now["sclk"], cpol, "sclk idles at CPOL");
            bits = 0;
            continue;
        }
        let leading = before["sclk"] == cpol && now["sclk"] != cpol;
        let trailing = before["sclk"] != cpol && now["sclk"] == cpol;
        if (cpha == 0 && leading) || (cpha == 1 && trailing) {
            let put = |byte: u64, bit: u64| {
                if lsb == 1 {
                    byte | bit << bits
                } else {
                    byte << 1 | bit
                }
            };
            mosi = put(if bits == 0 { 0 } else { mosi }, before["mosi"]);
            miso = put(if bits == 0 { 0 } else { miso }, before["miso"]);
            bits += 1;
            if bits == 8 {
                bytes.push((mosi, miso));
                bits = 0;
            }
        }
    }
    bytes
}

/// Runs bursts through a pair and checks each byte both ways: on the
/// wires, as the master got it, as the slave got it, and cs_n low for
/// each burst whole.
fn spi_check(
    name: &'static str,
    mode: Mode,
    divider: u64,
    slow: bool,
    bursts: &[Vec<(u8, u8)>],
) -> usize {
    let values = run(
        &spi_pair(name, mode, divider, slow),
        &spi_stimulus(bursts, divider, slow),
    );
    let sent: Vec<(u64, u64)> = bursts
        .iter()
        .flatten()
        .map(|(send, reply)| (u64::from(*send), u64::from(*reply)))
        .collect();
    assert_eq!(on_the_wires(&values, mode), sent, "{name}: on the wires");
    // Where done rises: the slave's lasts a cycle of its own clock, which
    // may be more than one of the master's.
    let at = |done: &str, data: &str| -> Vec<u64> {
        values
            .windows(2)
            .filter(|pair| pair[0][done] == 0 && pair[1][done] == 1)
            .map(|pair| pair[1][data])
            .collect()
    };
    let replies: Vec<u64> = sent.iter().map(|(_, reply)| *reply).collect();
    let sends: Vec<u64> = sent.iter().map(|(send, _)| *send).collect();
    assert_eq!(
        at("done", "got"),
        replies,
        "{name}: the master got the replies"
    );
    assert_eq!(
        at("slave_done", "slave_got"),
        sends,
        "{name}: the slave got the bytes"
    );
    let selects = values
        .windows(2)
        .filter(|pair| pair[0]["cs_n"] == 1 && pair[1]["cs_n"] == 0)
        .count();
    assert_eq!(
        selects,
        bursts.len(),
        "{name}: cs_n low once for each burst"
    );
    sent.len()
}

/// Bursts of one to four bytes at random, each way.
fn spi_bursts(rng: &mut Rng, count: usize) -> Vec<Vec<(u8, u8)>> {
    (0..count)
        .map(|_| {
            (0..=rng.next() % 4)
                .map(|_| (rng.next() as u8, rng.next() as u8))
                .collect()
        })
        .collect()
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn spi_master_and_slave_in_every_mode() {
    let mut rng = Rng(5);
    let mut bytes = 0;
    for cpol in [0, 1] {
        for cpha in [0, 1] {
            for lsb in [0, 1] {
                let mode = [cpol, cpha, lsb];
                let name: &'static str =
                    Box::leak(format!("spi_{cpol}{cpha}{lsb}").into_boxed_str());
                bytes += spi_check(name, mode, 4, false, &spi_bursts(&mut rng, 6));
            }
        }
    }
    // Every byte each way, in mode 0, in bursts of four.
    let every: Vec<Vec<(u8, u8)>> = (0..=255u8)
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|chunk| {
            chunk
                .iter()
                .map(|byte| (*byte, byte.wrapping_mul(37) ^ 0x5a))
                .collect()
        })
        .collect();
    bytes += spi_check("spi_every", [0, 0, 0], 4, false, &every);
    println!(
        "spi: {bytes} bytes each way in the four modes, either bit first, read off the wires, the same as Verilog under Icarus"
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn spi_slave_on_a_clock_of_its_own() {
    let mut rng = Rng(6);
    let mut bytes = 0;
    for (cpol, cpha) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let name: &'static str = Box::leak(format!("spi_slow_{cpol}{cpha}").into_boxed_str());
        bytes += spi_check(name, [cpol, cpha, 0], 8, true, &spi_bursts(&mut rng, 4));
    }
    println!(
        "spi: {bytes} bytes each way with the slave on a clock of half the master's, between its edges, the same as Verilog under Icarus"
    );
}

/// A slave alone, its lines driven by the test as a master might drive
/// them by hand: a byte broken off after three bits, cs_n high, then
/// whole bytes; the broken one forgotten and the rest taken whole.
#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn spi_slave_forgets_a_byte_broken_off() {
    let top = Top {
        name: "spi_alone",
        inputs: vec![
            ("clk", 1),
            ("rst", 1),
            ("sclk", 1),
            ("cs_n", 1),
            ("mosi", 1),
            ("reply", 8),
        ],
        outputs: vec![("miso", 1), ("done", 1), ("got", 8)],
        nets: vec![],
        instances: vec![(
            "slave",
            "spi_slave",
            vec![],
            vec![
                ("clk", "clk"),
                ("rst", "rst"),
                ("sclk", "sclk"),
                ("cs_n", "cs_n"),
                ("mosi", "mosi"),
                ("data_in", "reply"),
                ("miso", "miso"),
                ("done", "done"),
                ("data_out", "got"),
            ],
        )],
        verilog: "  spi_slave slave(clk, rst, sclk, cs_n, mosi, reply, miso, done, got);"
            .to_owned(),
    };
    // Mode 0, a half of sclk eight cycles: mosi set, then sclk up, down.
    let mut steps: Vec<Vec<(&'static str, u64)>> = vec![vec![("rst", 1), ("cs_n", 1)]; 4];
    steps.push(vec![("rst", 0)]);
    let wait = |steps: &mut Vec<Vec<(&'static str, u64)>>, cycles: usize| {
        steps.extend(std::iter::repeat_with(Vec::new).take(cycles));
    };
    let send = |steps: &mut Vec<Vec<(&'static str, u64)>>, byte: u8, bits: usize| {
        for bit in (8 - bits..8).rev() {
            steps.push(vec![("mosi", u64::from(byte >> bit & 1))]);
            wait(steps, 7);
            steps.push(vec![("sclk", 1)]);
            wait(steps, 7);
            steps.push(vec![("sclk", 0)]);
        }
    };
    steps.push(vec![("cs_n", 0)]);
    wait(&mut steps, 8);
    send(&mut steps, 0xff, 3);
    wait(&mut steps, 8);
    steps.push(vec![("cs_n", 1)]);
    wait(&mut steps, 16);
    steps.push(vec![("cs_n", 0)]);
    wait(&mut steps, 8);
    for byte in [0xa5, 0x3c] {
        send(&mut steps, byte, 8);
    }
    wait(&mut steps, 8);
    steps.push(vec![("cs_n", 1)]);
    wait(&mut steps, 16);
    let values = run(&top, &steps);
    let got: Vec<u64> = values
        .iter()
        .filter(|each| each["done"] == 1)
        .map(|each| each["got"])
        .collect();
    assert_eq!(got, [0xa5, 0x3c], "the three bits broken off are forgotten");
    println!(
        "spi: a byte broken off by cs_n forgotten, the bytes after it taken whole, the same as Verilog under Icarus"
    );
}

// ---- P3: I2C ----

/// A master and two slaves on one bus, each line the NOR of what pulls it
/// low: slave `a` at 66, slave `b` at 33, each with its own stretch; `b`
/// on `slow`, a clock of its own, if `slow`.
fn i2c_bus(name: &'static str, divider: u64, stretch: [u64; 2], slow: bool) -> Top {
    let b_clock = if slow { "slow" } else { "clk" };
    let slave = |address: u64,
                 stretch: u64,
                 clock: &'static str,
                 scl: &'static str,
                 sda: &'static str|
     -> Placed {
        (
            if address == 66 { "a" } else { "b" },
            "i2c_slave",
            vec![("ADDRESS", address), ("STRETCH", stretch)],
            vec![
                ("clk", clock),
                ("rst", "rst"),
                ("scl_in", "scl"),
                ("sda_in", "sda"),
                ("scl_low", scl),
                ("sda_low", sda),
            ],
        )
    };
    Top {
        name,
        inputs: vec![
            ("clk", 1),
            ("slow", 1),
            ("rst", 1),
            ("go", 1),
            ("cmd_start", 1),
            ("cmd_write", 1),
            ("cmd_read", 1),
            ("cmd_stop", 1),
            ("nack_in", 1),
            ("data_in", 8),
        ],
        outputs: vec![
            ("scl", 1),
            ("sda", 1),
            ("busy", 1),
            ("done", 1),
            ("nack", 1),
            ("got", 8),
        ],
        nets: vec![
            ("m_scl_low", 1),
            ("m_sda_low", 1),
            ("a_scl_low", 1),
            ("a_sda_low", 1),
            ("b_scl_low", 1),
            ("b_sda_low", 1),
        ],
        instances: vec![
            (
                "master",
                "i2c_master",
                vec![("DIVIDER", divider)],
                vec![
                    ("clk", "clk"),
                    ("rst", "rst"),
                    ("go", "go"),
                    ("cmd_start", "cmd_start"),
                    ("cmd_write", "cmd_write"),
                    ("cmd_read", "cmd_read"),
                    ("cmd_stop", "cmd_stop"),
                    ("nack_in", "nack_in"),
                    ("data_in", "data_in"),
                    ("scl_in", "scl"),
                    ("sda_in", "sda"),
                    ("scl_low", "m_scl_low"),
                    ("sda_low", "m_sda_low"),
                    ("busy", "busy"),
                    ("done", "done"),
                    ("nack", "nack"),
                    ("data_out", "got"),
                ],
            ),
            slave(66, stretch[0], "clk", "a_scl_low", "a_sda_low"),
            slave(33, stretch[1], b_clock, "b_scl_low", "b_sda_low"),
            (
                "scl_line",
                "nor",
                vec![("INPUTS", 3)],
                vec![
                    ("A", "m_scl_low"),
                    ("B", "a_scl_low"),
                    ("C", "b_scl_low"),
                    ("Y", "scl"),
                ],
            ),
            (
                "sda_line",
                "nor",
                vec![("INPUTS", 3)],
                vec![
                    ("A", "m_sda_low"),
                    ("B", "a_sda_low"),
                    ("C", "b_sda_low"),
                    ("Y", "sda"),
                ],
            ),
        ],
        verilog: format!(
            "  wire m_scl_low, m_sda_low, a_scl_low, a_sda_low, b_scl_low, b_sda_low;\n  assign scl = !(m_scl_low || a_scl_low || b_scl_low);\n  assign sda = !(m_sda_low || a_sda_low || b_sda_low);\n  i2c_master #(.DIVIDER({divider})) master(clk, rst, go, cmd_start, cmd_write, cmd_read, cmd_stop, nack_in, data_in, scl, sda, m_scl_low, m_sda_low, busy, done, nack, got);\n  i2c_slave #(.ADDRESS(66), .STRETCH({})) a(clk, rst, scl, sda, a_scl_low, a_sda_low);\n  i2c_slave #(.ADDRESS(33), .STRETCH({})) b({b_clock}, rst, scl, sda, b_scl_low, b_sda_low);",
            stretch[0], stretch[1]
        ),
    }
}

/// An order to the master, a command, and what it should give: a write's
/// acknowledge (false if not given), a read's byte.
#[derive(Clone, Copy)]
struct Order {
    start: bool,
    write: Option<u8>,
    read: Option<bool>,
    stop: bool,
    expect: Expect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Expect {
    Acked(bool),
    Byte(u8),
    Nothing,
}

/// The commands of a session on the bus, what each gives, and what is on
/// the wires: each transfer, from a start to a start or a stop, as its
/// bytes and whether each was acknowledged.
#[derive(Default)]
struct Talk {
    commands: Vec<Order>,
    transfers: Vec<Vec<(u8, bool)>>,
}

impl Talk {
    fn command(
        &mut self,
        start: bool,
        write: Option<u8>,
        read: Option<bool>,
        stop: bool,
        expect: Expect,
    ) {
        self.commands.push(Order {
            start,
            write,
            read,
            stop,
            expect,
        });
    }

    /// Bytes written at a pointer: a start, the address, the pointer, the
    /// bytes, a stop.
    fn write(&mut self, address: u8, pointer: u8, bytes: &[u8]) {
        self.command(true, Some(address << 1), None, false, Expect::Acked(true));
        self.command(
            false,
            Some(pointer),
            None,
            bytes.is_empty(),
            Expect::Acked(true),
        );
        for (number, byte) in bytes.iter().enumerate() {
            self.command(
                false,
                Some(*byte),
                None,
                number + 1 == bytes.len(),
                Expect::Acked(true),
            );
        }
        let mut transfer = vec![(address << 1, true), (pointer, true)];
        transfer.extend(bytes.iter().map(|byte| (*byte, true)));
        self.transfers.push(transfer);
    }

    /// Bytes read from a pointer: the pointer written, a repeated start,
    /// the address to read, the bytes, the last not acknowledged, a stop.
    fn read(&mut self, address: u8, pointer: u8, bytes: &[u8]) {
        self.command(true, Some(address << 1), None, false, Expect::Acked(true));
        self.command(false, Some(pointer), None, false, Expect::Acked(true));
        self.command(
            true,
            Some(address << 1 | 1),
            None,
            false,
            Expect::Acked(true),
        );
        for (number, byte) in bytes.iter().enumerate() {
            let last = number + 1 == bytes.len();
            self.command(false, None, Some(last), last, Expect::Byte(*byte));
        }
        self.transfers
            .push(vec![(address << 1, true), (pointer, true)]);
        let mut transfer = vec![(address << 1 | 1, true)];
        transfer.extend(
            bytes
                .iter()
                .enumerate()
                .map(|(number, byte)| (*byte, number + 1 < bytes.len())),
        );
        self.transfers.push(transfer);
    }

    /// An address that is no one's: not acknowledged; then a stop alone.
    fn no_one(&mut self, address: u8) {
        self.command(true, Some(address << 1), None, false, Expect::Acked(false));
        self.command(false, None, None, true, Expect::Nothing);
        self.transfers.push(vec![(address << 1, false)]);
    }

    /// The stimulus: each command given with go, then time for it to end.
    fn stimulus(&self, divider: u64, stretch: u64, slow: bool) -> Vec<Vec<(&'static str, u64)>> {
        let wait = (48 * (divider + 3) + 2 * stretch + 40) as usize;
        let mut steps: Vec<Vec<(&'static str, u64)>> = vec![vec![("rst", 1)]; 6];
        steps.push(vec![("rst", 0)]);
        steps.extend(std::iter::repeat_with(Vec::new).take(20));
        for command in &self.commands {
            steps.push(vec![
                ("go", 1),
                ("cmd_start", u64::from(command.start)),
                ("cmd_write", u64::from(command.write.is_some())),
                ("cmd_read", u64::from(command.read.is_some())),
                ("cmd_stop", u64::from(command.stop)),
                ("nack_in", u64::from(command.read == Some(true))),
                ("data_in", u64::from(command.write.unwrap_or(0))),
            ]);
            steps.push(vec![("go", 0)]);
            steps.extend(std::iter::repeat_with(Vec::new).take(wait));
        }
        if slow {
            for (number, step) in steps.iter_mut().enumerate() {
                step.push(("slow", (number % 2) as u64));
            }
        }
        steps
    }
}

/// The transfers on the wires, read from scl and sda alone: a start or a
/// stop where sda changes while scl is high, a bit where scl rises, nine
/// to a byte and its acknowledge. Also the shortest time scl is high
/// within a transfer, and the longest it is low.
fn i2c_wires(values: &[BTreeMap<&'static str, u64>]) -> (Vec<Vec<(u8, bool)>>, usize, usize) {
    let mut transfers = Vec::new();
    let mut transfer: Option<Vec<(u8, bool)>> = None;
    let (mut bits, mut byte) = (0, 0u16);
    let (mut high, mut low, mut shortest_high, mut longest_low) = (0, 0, usize::MAX, 0);
    for pair in values.windows(2) {
        let (before, now) = (&pair[0], &pair[1]);
        if before["scl"] == 1 && now["scl"] == 1 && before["sda"] != now["sda"] {
            if let Some(done) = transfer.take() {
                transfers.push(done);
            }
            if now["sda"] == 0 {
                transfer = Some(Vec::new());
                (bits, byte) = (0, 0);
            }
        }
        if before["scl"] == 0
            && now["scl"] == 1
            && let Some(transfer) = transfer.as_mut()
        {
            byte = byte << 1 | now["sda"] as u16;
            bits += 1;
            if bits == 9 {
                transfer.push(((byte >> 1) as u8, byte & 1 == 0));
                (bits, byte) = (0, 0);
            }
        }
        // How long scl stays at each level, while a transfer is on.
        if now["scl"] == 1 {
            high += 1;
            if low > 0 && transfer.is_some() {
                longest_low = longest_low.max(low);
            }
            low = 0;
        } else {
            low += 1;
            if high > 0 && transfer.is_some() {
                shortest_high = shortest_high.min(high);
            }
            high = 0;
        }
    }
    (transfers, shortest_high, longest_low)
}

/// Runs a session and checks it: each command's acknowledge or byte, the
/// transfers on the wires, and scl high for a quarter or more each time.
fn i2c_check(
    name: &'static str,
    session: &Talk,
    divider: u64,
    stretch: [u64; 2],
    slow: bool,
) -> (usize, usize) {
    let top = i2c_bus(name, divider, stretch, slow);
    let values = run(
        &top,
        &session.stimulus(divider, stretch[0].max(stretch[1]), slow),
    );
    let dones: Vec<&BTreeMap<&str, u64>> = values
        .windows(2)
        .filter(|pair| pair[0]["done"] == 0 && pair[1]["done"] == 1)
        .map(|pair| &pair[1])
        .collect();
    assert_eq!(
        dones.len(),
        session.commands.len(),
        "{name}: done once a command"
    );
    for (number, (command, done)) in session.commands.iter().zip(&dones).enumerate() {
        let got = match command.expect {
            Expect::Acked(_) => Expect::Acked(done["nack"] == 0),
            Expect::Byte(_) => Expect::Byte(done["got"] as u8),
            Expect::Nothing => Expect::Nothing,
        };
        assert_eq!(got, command.expect, "{name}: command {number}");
    }
    let (transfers, shortest_high, longest_low) = i2c_wires(&values);
    assert_eq!(transfers, session.transfers, "{name}: on the wires");
    assert!(
        shortest_high > divider as usize,
        "{name}: scl high {shortest_high} cycles, a quarter is {divider}"
    );
    (session.commands.len(), longest_low)
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn i2c_master_and_two_slaves() {
    let mut session = Talk::default();
    session.write(66, 2, &[0x11, 0x22, 0x33]);
    session.read(66, 3, &[0x22, 0x33]);
    session.no_one(0x40);
    session.write(33, 0, &[0xab, 0xcd]);
    session.read(33, 0, &[0xab, 0xcd]);
    // The pointer steps from the last register to the first.
    session.write(66, 7, &[0x5a, 0x77]);
    session.read(66, 7, &[0x5a, 0x77]);
    // Rounds at random: bytes written at a pointer to one slave or the
    // other, and read back.
    let mut rng = Rng(7);
    let mut rounds = 0;
    for _ in 0..6 {
        let address = if rng.next() & 1 == 0 { 66 } else { 33 };
        let pointer = (rng.next() % 4) as u8;
        let bytes: Vec<u8> = (0..1 + rng.next() % 4).map(|_| rng.next() as u8).collect();
        session.write(address, pointer, &bytes);
        session.read(address, pointer, &bytes);
        rounds += 1;
    }
    let (commands, longest_low) = i2c_check("i2c_two", &session, 4, [0, 20], false);
    assert!(
        longest_low >= 20,
        "slave b held scl low its 20 cycles: {longest_low}"
    );
    println!(
        "i2c: {commands} commands, {rounds} rounds at random, a master and two slaves, one stretching the clock, read off the wires, the same as Verilog under Icarus"
    );
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn i2c_slave_on_a_clock_of_its_own() {
    let mut session = Talk::default();
    session.write(33, 1, &[0x96, 0x69, 0xf0]);
    session.read(33, 1, &[0x96, 0x69, 0xf0]);
    session.no_one(0x7f);
    session.write(66, 5, &[0x0f]);
    session.read(66, 5, &[0x0f]);
    let (commands, _) = i2c_check("i2c_slow", &session, 8, [3, 10], true);
    println!(
        "i2c: {commands} commands with a slave on a clock of half the master's, between its edges, the same as Verilog under Icarus"
    );
}

// ---- P4a: the timing of a CAN bit ----

/// A node's timing alone, its `rx` driven by the test: `[BRP, SEG1, SEG2,
/// SJW]`.
fn can_timing_top(name: &'static str, [brp, seg1, seg2, sjw]: [u64; 4]) -> Top {
    Top {
        name,
        inputs: vec![("clk", 1), ("rst", 1), ("rx", 1), ("hard", 1)],
        outputs: vec![("value", 1), ("sample", 1), ("bit_start", 1)],
        nets: vec![("tx", 1), ("one", 1)],
        instances: vec![
            ("one", "const", vec![("VALUE", 1)], vec![("Y", "one")]),
            (
                "timing",
                "can_timing",
                vec![("BRP", brp), ("SEG1", seg1), ("SEG2", seg2), ("SJW", sjw)],
                vec![
                    ("clk", "clk"),
                    ("rst", "rst"),
                    ("rx", "rx"),
                    ("tx_bit", "one"),
                    ("hard", "hard"),
                    ("tx", "tx"),
                    ("value", "value"),
                    ("sample", "sample"),
                    ("bit_start", "bit_start"),
                ],
            ),
        ],
        verilog: format!(
            "  wire tx;\n  can_timing #(.BRP({brp}), .SEG1({seg1}), .SEG2({seg2}), .SJW({sjw})) timing(clk, rst, rx, 1'b1, hard, tx, value, sample, bit_start);"
        ),
    }
}

/// Frames of bits at random, stuffed as CAN stuffs them (after five bits
/// alike, one the other way), each from a start of frame, on a bus whose
/// bit is `length` cycles, a fraction off the node's; idle between, at
/// random lengths. Returns the stimulus and, for each cycle, the bus and
/// which bit of a frame it is in, if any.
#[allow(clippy::type_complexity)]
fn can_stream(
    rng: &mut Rng,
    frames: usize,
    bits: usize,
    length: f64,
    long: bool,
) -> (Vec<Vec<(&'static str, u64)>>, Vec<(u64, Option<usize>)>) {
    let mut bus: Vec<(u64, Option<usize>)> = vec![(1, None); 8];
    let mut number = 0;
    for _ in 0..frames {
        // Idle, a whole number of cycles at random, then the frame.
        let idle = (12.0 * length) as usize + (rng.next() % 40) as usize;
        bus.extend(std::iter::repeat_n((1, None), idle));
        let mut frame = vec![0u64];
        let (mut last, mut run) = (0, 1);
        while frame.len() < bits {
            let bit = if run == 5 {
                1 - last
            } else if long {
                // Mostly the same again: runs of five, edges as far
                // apart as stuffing lets them be.
                if rng.next() & 7 == 0 { 1 - last } else { last }
            } else {
                rng.next() & 1
            };
            run = if bit == last { run + 1 } else { 1 };
            last = bit;
            frame.push(bit);
        }
        let start = bus.len();
        let end = start + (bits as f64 * length).round() as usize;
        for cycle in start..end {
            let index = ((cycle - start) as f64 / length) as usize;
            bus.push((
                frame[index.min(bits - 1)],
                Some(number + index.min(bits - 1)),
            ));
        }
        number += bits;
    }
    bus.extend(std::iter::repeat_n((1, None), (14.0 * length) as usize));
    // hard while idle: from a frame's end until half a bit into the next.
    let mut steps: Vec<Vec<(&'static str, u64)>> = Vec::new();
    for (cycle, (level, bit)) in bus.iter().enumerate() {
        let mut step = vec![("rx", *level), ("rst", u64::from(cycle < 4))];
        let into = bus[cycle.saturating_sub((length / 2.0) as usize)].1;
        step.push(("hard", u64::from(bit.is_none() || into.is_none())));
        steps.push(step);
    }
    (steps, bus)
}

/// Checks a node's samples against the bus: each bit of a frame sampled
/// once, each sample the bus where it was taken, and the fewest cycles
/// from a sample to an edge of the bus.
fn can_samples(
    values: &[BTreeMap<&'static str, u64>],
    bus: &[(u64, Option<usize>)],
    name: &str,
) -> (usize, usize, Vec<usize>) {
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    let mut closest = usize::MAX;
    let mut offsets = Vec::new();
    let mut starts: BTreeMap<usize, usize> = BTreeMap::new();
    for (cycle, (_, bit)) in bus.iter().enumerate() {
        if let Some(bit) = bit {
            starts.entry(*bit).or_insert(cycle);
        }
    }
    for (cycle, each) in values.iter().enumerate() {
        if each["sample"] != 1 || cycle < 1 || cycle + 1 >= values.len() {
            continue;
        }
        // The node samples rx as it was two cycles before.
        let at = cycle - 1;
        assert_eq!(
            values[cycle + 1]["value"],
            bus[at].0,
            "{name}: the sample at cycle {cycle}"
        );
        if let Some(bit) = bus[at].1 {
            *seen.entry(bit).or_default() += 1;
            offsets.push(at - starts[&bit]);
            let edge = (1..)
                .find(|d: &usize| {
                    at < *d
                        || at + d >= bus.len()
                        || bus[at - d].0 != bus[at].0
                        || bus[at + d].0 != bus[at].0
                })
                .unwrap();
            closest = closest.min(edge);
        }
    }
    let bits = bus
        .iter()
        .filter_map(|(_, bit)| *bit)
        .max()
        .map_or(0, |last| last + 1);
    for bit in 0..bits {
        assert_eq!(seen.get(&bit), Some(&1), "{name}: bit {bit} sampled once");
    }
    (bits, closest, offsets)
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn can_bit_timing_follows_a_bus_off_its_clock() {
    let mut rng = Rng(11);
    let mut runs = 0;
    // Each setting to as far off as it holds: the first, a jump of one
    // quantum in eight (by the standard's rule, SJW / 20 bits, good to
    // 0.6%), to 1%; the rest to 2%.
    for (setting, most) in [
        ([2u64, 5, 2, 1], 0.01),
        ([2, 6, 3, 2], 0.02),
        ([1, 10, 5, 4], 0.02),
        ([3, 4, 3, 3], 0.02),
    ] {
        let [brp, seg1, seg2, _] = setting;
        for off in [0.0, most / 2.0, -most / 2.0, most, -most] {
            // Bits at random, and runs of five, the edges far apart.
            for long in [false, true] {
                let length = (brp * (1 + seg1 + seg2)) as f64 * (1.0 + off);
                let (steps, bus) = can_stream(&mut rng, 3, 90, length, long);
                let name: &'static str = Box::leak(
                    format!(
                        "can_timing_{brp}_{seg1}_{seg2}_{}_{}",
                        if off < 0.0 { "fast" } else { "slow" },
                        runs
                    )
                    .into_boxed_str(),
                );
                let values = run(&can_timing_top(name, setting), &steps);
                let (bits, closest, offsets) = can_samples(&values, &bus, name);
                assert_eq!(bits, 270, "{name}");
                assert!(
                    closest >= 2,
                    "{name}: a sample {closest} cycles from an edge"
                );
                if off == 0.0 {
                    // At the bus's own rate, where SEG1 ends: the end of
                    // the sync quantum and SEG1, less the two registers,
                    // within the quantum the bus's edge fell in.
                    let at = (brp * (1 + seg1)) as usize;
                    for offset in &offsets {
                        assert!(
                            (at - brp as usize - 1..at).contains(offset),
                            "{name}: sampled {offset} cycles into a bit, not {}..{}",
                            at - brp as usize - 1,
                            at - 1
                        );
                    }
                }
                runs += 1;
            }
        }
    }
    println!(
        "can timing: {runs} runs of three frames of 90 stuffed bits, at four settings, the bus off by up to 1% or 2% either way, each bit sampled once and clear of its edges, at the bus's own rate where SEG1 ends, the same as Verilog under Icarus"
    );
}

/// Noise on the bus: a dominant glitch of a quantum or two now and then,
/// soon after where the node samples a recessive bit. Each is an edge
/// early by more than SJW, taken as the standard has it: the bit is
/// shortened by SJW, and later edges bring it back. Each cycle the same as
/// the Verilog under Icarus.
#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn can_bit_timing_through_glitches() {
    let mut rng = Rng(12);
    let mut glitches = 0;
    for setting in [[2u64, 6, 3, 2], [1, 10, 5, 4], [1, 8, 5, 2], [3, 4, 3, 3]] {
        let [brp, seg1, seg2, _] = setting;
        let length = (brp * (1 + seg1 + seg2)) as f64;
        for run_number in 0..2 {
            let (mut steps, bus) = can_stream(&mut rng, 3, 90, length, run_number == 1);
            // Glitches in recessive bits.
            let mut last = 0;
            for cycle in 1..bus.len() {
                let (level, bit) = bus[cycle];
                let start = bus[cycle - 1].1 != bit;
                if start && level == 1 && bit.is_some() && cycle > last + 40 && rng.next() & 3 == 0
                {
                    // Just after the sample point, where SJW is too little to reach
                    // the edge: the bit ends there, or SEG2 is shortened.
                    let at =
                        cycle + (brp * (1 + seg1)) as usize + (rng.next() % (2 * brp)) as usize;
                    let width = (brp + rng.next() % (brp + 1)) as usize;
                    if at + width < bus.len()
                        && bus[at..at + width].iter().all(|(level, _)| *level == 1)
                    {
                        for step in &mut steps[at..at + width] {
                            step.retain(|(name, _)| *name != "rx");
                            step.push(("rx", 0));
                        }
                        glitches += 1;
                        last = cycle;
                    }
                }
            }
            let name: &'static str =
                Box::leak(format!("can_glitch_{brp}_{seg1}_{seg2}_{run_number}").into_boxed_str());
            run(&can_timing_top(name, setting), &steps);
        }
    }
    assert!(glitches > 30, "{glitches} glitches");
    println!(
        "can timing: {glitches} glitches on the bus, each an early edge, the same as Verilog under Icarus"
    );
}

// ---- P4b: CAN frames ----

/// A frame of CAN: its identifier, extended or not, remote or not, its
/// DLC and its data, the first byte in bits 63 to 56.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    id: u32,
    ext: bool,
    rtr: bool,
    dlc: u8,
    data: u64,
}

impl Frame {
    /// The bytes it carries: none if remote, else its DLC, at most 8.
    fn length(&self) -> u32 {
        if self.rtr {
            0
        } else {
            u32::from(self.dlc.min(8))
        }
    }

    /// As a receiver gives it: the identifier to its width, the data to
    /// its length, the rest 0.
    fn received(&self) -> Frame {
        let bits = 8 * self.length();
        Frame {
            id: if self.ext {
                self.id & 0x1fff_ffff
            } else {
                self.id & 0x7ff
            },
            data: if bits == 0 {
                0
            } else {
                self.data & (u64::MAX << (64 - bits))
            },
            ..*self
        }
    }
}

const CAN_PINS: [&str; 20] = [
    "clk", "rst", "rx", "send", "tx_id", "tx_ext", "tx_rtr", "tx_dlc", "tx_data", "tx", "busy",
    "tx_done", "acked", "lost", "rx_valid", "rx_id", "rx_ext", "rx_rtr", "rx_dlc", "rx_data",
];

/// Controllers on one bus, the AND of what they send, each with a send
/// and a frame of its own; each one's inputs and outputs as
/// `<pin>_<name>`.
fn can_bus_top(
    name: &'static str,
    nodes: &[&'static str],
    [brp, seg1, seg2, sjw]: [u64; 4],
) -> Top {
    let named = |pin: &str, node: &str| -> &'static str {
        Box::leak(format!("{pin}_{node}").into_boxed_str())
    };
    let mut inputs = vec![("clk", 1), ("rst", 1)];
    let mut outputs = vec![("bus", 1)];
    let mut instances: Vec<Placed> = Vec::new();
    let mut verilog = String::new();
    for node in nodes {
        for (pin, width) in [
            ("send", 1),
            ("tx_id", 29),
            ("tx_ext", 1),
            ("tx_rtr", 1),
            ("tx_dlc", 4),
            ("tx_data", 64),
        ] {
            inputs.push((named(pin, node), width));
        }
        for (pin, width) in [
            ("tx", 1),
            ("busy", 1),
            ("tx_done", 1),
            ("acked", 1),
            ("lost", 1),
            ("rx_valid", 1),
            ("rx_id", 29),
            ("rx_ext", 1),
            ("rx_rtr", 1),
            ("rx_dlc", 4),
            ("rx_data", 64),
        ] {
            outputs.push((named(pin, node), width));
        }
        let on = |pin: &'static str| -> &'static str {
            match pin {
                "clk" | "rst" => pin,
                "rx" => "bus",
                _ => named(pin, node),
            }
        };
        instances.push((
            node,
            "can_controller",
            vec![("BRP", brp), ("SEG1", seg1), ("SEG2", seg2), ("SJW", sjw)],
            CAN_PINS.iter().map(|pin| (*pin, on(pin))).collect(),
        ));
        let wiring: Vec<&str> = CAN_PINS.iter().map(|pin| on(pin)).collect();
        writeln!(verilog, "  can_controller #(.BRP({brp}), .SEG1({seg1}), .SEG2({seg2}), .SJW({sjw})) {node}({});", wiring.join(", ")).unwrap();
    }
    let txs: Vec<&'static str> = nodes.iter().map(|node| named("tx", node)).collect();
    let letters = ["A", "B", "C", "D"];
    instances.push((
        "line",
        "and",
        vec![("INPUTS", nodes.len() as u64)],
        txs.iter()
            .zip(letters)
            .map(|(tx, letter)| (letter, *tx))
            .chain(std::iter::once(("Y", "bus")))
            .collect(),
    ));
    writeln!(verilog, "  assign bus = {};", txs.join(" & ")).unwrap();
    Top {
        name,
        inputs,
        outputs,
        nets: vec![],
        instances,
        verilog,
    }
}

/// Each frame sent by its node, one at a time, each given time to end.
fn can_frames_stimulus(
    frames: &[(&'static str, Frame)],
    bit: usize,
) -> Vec<Vec<(&'static str, u64)>> {
    let groups: Vec<Vec<(&'static str, Frame)>> = frames.iter().map(|each| vec![*each]).collect();
    can_groups_stimulus(&groups, bit)
}

/// Groups of frames, those of a group sent at once, each by its node,
/// each group given time for all of its frames to end.
fn can_groups_stimulus(
    groups: &[Vec<(&'static str, Frame)>],
    bit: usize,
) -> Vec<Vec<(&'static str, u64)>> {
    let named = |pin: &str, node: &str| -> &'static str {
        Box::leak(format!("{pin}_{node}").into_boxed_str())
    };
    let mut steps: Vec<Vec<(&'static str, u64)>> = vec![vec![("rst", 1)]; 4];
    steps.push(vec![("rst", 0)]);
    steps.extend(std::iter::repeat_with(Vec::new).take(20 * bit));
    for group in groups {
        let mut step = Vec::new();
        let mut off = Vec::new();
        let mut bits = 0;
        for (node, frame) in group {
            step.extend([
                (named("tx_id", node), u64::from(frame.id)),
                (named("tx_ext", node), u64::from(frame.ext)),
                (named("tx_rtr", node), u64::from(frame.rtr)),
                (named("tx_dlc", node), u64::from(frame.dlc)),
                (named("tx_data", node), frame.data),
                (named("send", node), 1),
            ]);
            off.push((named("send", node), 0));
            // Time for the frame: its bits, a stuff bit in four at most,
            // and a few more.
            bits += (44 + 20 * usize::from(frame.ext) + 8 * frame.length() as usize) * 5 / 4 + 6;
        }
        steps.push(step);
        steps.push(off);
        steps.extend(std::iter::repeat_with(Vec::new).take(bits * bit));
    }
    steps
}

/// The CRC of CAN, worked out here: of 15 bits, the polynomial 0x4599.
fn crc15(bits: &[u64]) -> u64 {
    bits.iter().fold(0, |crc, bit| {
        let flip = bit ^ (crc >> 14 & 1);
        let shifted = (crc << 1) & 0x7fff;
        if flip == 1 { shifted ^ 0x4599 } else { shifted }
    })
}

/// The frames on the bus, read off it alone: from each start of frame,
/// a bit each `bit` cycles from the last edge, read in its middle; the stuff bits taken out
/// up to the CRC's end (each the other way from the five before), the
/// fields read, the CRC worked out and compared, the delimiters, the
/// acknowledge (dominant: someone acknowledged) and the end of frame.
fn can_on_the_wires(values: &[BTreeMap<&'static str, u64>], bit: usize) -> Vec<Frame> {
    let bus: Vec<u64> = values.iter().map(|each| each["bus"]).collect();
    let mut frames = Vec::new();
    let mut cycle = 1;
    while cycle < bus.len() {
        if !(bus[cycle - 1] == 1 && bus[cycle] == 0) {
            cycle += 1;
            continue;
        }
        // Bits a `bit` apart from the last edge, read in their middle.
        let mut boundary = cycle;
        // The next bit starts at an edge within half a bit of where it
        // should, or where it should if none.
        let mut raw = || {
            let middle = boundary + bit / 2;
            let value = bus[middle];
            let reach = (boundary + bit + bit / 2).min(bus.len());
            boundary = (middle + 1..reach)
                .find(|at| bus[*at] != bus[at - 1])
                .unwrap_or(boundary + bit);
            value
        };
        // Destuffed bits, and the stuffed ones counted.
        let (mut last, mut run) = (2, 0);
        let mut bits: Vec<u64> = Vec::new();
        let mut take = |raw: &mut dyn FnMut() -> u64, bits: &mut Vec<u64>| -> u64 {
            if run == 5 {
                let stuff = raw();
                assert_ne!(stuff, last, "a stuff bit, the other way");
                (last, run) = (stuff, 1);
            }
            let value = raw();
            run = if value == last { run + 1 } else { 1 };
            last = value;
            bits.push(value);
            value
        };
        let mut field = |count: usize, raw: &mut dyn FnMut() -> u64, bits: &mut Vec<u64>| -> u64 {
            (0..count).fold(0, |word, _| word << 1 | take(raw, bits))
        };
        assert_eq!(field(1, &mut raw, &mut bits), 0, "the start of frame");
        let id_a = field(11, &mut raw, &mut bits);
        let rtr_a = field(1, &mut raw, &mut bits);
        let ext = field(1, &mut raw, &mut bits) == 1;
        let (id, rtr) = if ext {
            assert_eq!(rtr_a, 1, "SRR recessive");
            let id_b = field(18, &mut raw, &mut bits);
            let rtr = field(1, &mut raw, &mut bits);
            assert_eq!(field(2, &mut raw, &mut bits), 0, "r1 and r0 dominant");
            (id_a << 18 | id_b, rtr == 1)
        } else {
            assert_eq!(field(1, &mut raw, &mut bits), 0, "r0 dominant");
            (id_a, rtr_a == 1)
        };
        let dlc = field(4, &mut raw, &mut bits) as u8;
        let mut frame = Frame {
            id: id as u32,
            ext,
            rtr,
            dlc,
            data: 0,
        };
        let length = frame.length();
        for byte in 0..length {
            frame.data |= field(8, &mut raw, &mut bits) << (56 - 8 * byte);
        }
        let worked_out = crc15(&bits);
        let sent = field(15, &mut raw, &mut bits);
        assert_eq!(sent, worked_out, "the CRC of {frame:?}");
        if run == 5 {
            assert_ne!(raw(), last, "a stuff bit after the CRC");
        }
        assert_eq!(raw(), 1, "the CRC delimiter");
        assert_eq!(raw(), 0, "the acknowledge, given");
        assert_eq!(raw(), 1, "the acknowledge delimiter");
        for _ in 0..7 {
            assert_eq!(raw(), 1, "the end of frame");
        }
        frames.push(frame);
        cycle = boundary;
    }
    frames
}

/// Sends frames on a bus and checks each: on the wires, at each node not
/// sending it as received, and at its sender done and acknowledged.
fn can_frames_check(
    name: &'static str,
    nodes: &[&'static str],
    setting: [u64; 4],
    frames: &[(&'static str, Frame)],
) -> usize {
    let [brp, seg1, seg2, _] = setting;
    let bit = (brp * (1 + seg1 + seg2)) as usize;
    let values = run(
        &can_bus_top(name, nodes, setting),
        &can_frames_stimulus(frames, bit),
    );
    let expected: Vec<Frame> = frames.iter().map(|(_, frame)| frame.received()).collect();
    assert_eq!(
        can_on_the_wires(&values, bit),
        expected,
        "{name}: on the wires"
    );
    for node in nodes {
        let pin = |pin: &str| -> String { format!("{pin}_{node}") };
        let received: Vec<Frame> = values
            .iter()
            .filter(|each| each[pin("rx_valid").as_str()] == 1)
            .map(|each| Frame {
                id: each[pin("rx_id").as_str()] as u32,
                ext: each[pin("rx_ext").as_str()] == 1,
                rtr: each[pin("rx_rtr").as_str()] == 1,
                dlc: each[pin("rx_dlc").as_str()] as u8,
                data: each[pin("rx_data").as_str()],
            })
            .collect();
        let others: Vec<Frame> = frames
            .iter()
            .filter(|(by, _)| by != node)
            .map(|(_, frame)| frame.received())
            .collect();
        assert_eq!(received, others, "{name}: received at {node}");
        let done: Vec<u64> = values
            .iter()
            .filter(|each| each[pin("tx_done").as_str()] == 1)
            .map(|each| each[pin("acked").as_str()])
            .collect();
        let sent = frames.iter().filter(|(by, _)| by == node).count();
        assert_eq!(
            done,
            vec![1; sent],
            "{name}: {node} done, acknowledged, once a frame"
        );
    }
    frames.len()
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn can_frames_of_every_kind() {
    let mut rng = Rng(13);
    let mut frames: Vec<(&'static str, Frame)> = Vec::new();
    let mut add = |frame: Frame| {
        let by = if frames.len().is_multiple_of(2) {
            "a"
        } else {
            "b"
        };
        frames.push((by, frame));
    };
    // Every DLC, standard and extended, data and remote.
    for dlc in 0..16u8 {
        for (ext, rtr) in [(false, false), (true, false), (false, true), (true, true)] {
            add(Frame {
                id: rng.next() as u32 & 0x1fff_ffff,
                ext,
                rtr,
                dlc,
                data: rng.next(),
            });
        }
    }
    // The most stuffing: identifiers and data all one way.
    for (id, data) in [
        (0, 0),
        (0x1fff_ffff, u64::MAX),
        (0, u64::MAX),
        (0x1fff_ffff, 0),
    ] {
        for ext in [false, true] {
            add(Frame {
                id,
                ext,
                rtr: false,
                dlc: 8,
                data,
            });
        }
    }
    let count = can_frames_check("can_frames", &["a", "b", "c"], [1, 5, 2, 1], &frames);
    println!(
        "can frames: {count} frames, standard and extended, data and remote, every DLC, read off the wires with their CRC worked out, received at the other two, done and acknowledged, the same as Verilog under Icarus"
    );
}

/// A frame with a bit of its data turned dominant on the bus: its CRC
/// wrong at both receivers, it is not acknowledged, nor received, and its
/// sender is done with it unacknowledged.
#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn can_frame_hit_on_the_bus_is_not_acknowledged() {
    let setting = [1, 5, 2, 1];
    let bit = 8;
    // A frame whose data goes 0101...: a 1 turned 0 makes three alike,
    // and the stuffing stays as it was.
    let frame = Frame {
        id: 0x2a5,
        ext: false,
        rtr: false,
        dlc: 8,
        data: 0x5555_5555_5555_5555,
    };
    let mut top = can_bus_top("can_hit", &["a", "b", "c"], setting);
    top.inputs.push(("noise", 1));
    if let Some((_, _, params, conn)) = top.instances.iter_mut().find(|(name, ..)| *name == "line")
    {
        params[0].1 += 1;
        conn.insert(conn.len() - 1, ("D", "noise"));
    }
    top.verilog = top
        .verilog
        .replace("assign bus = ", "assign bus = noise & ");
    let quiet = |steps: &mut Vec<Vec<(&'static str, u64)>>| {
        for step in steps.iter_mut() {
            step.push(("noise", 1));
        }
    };
    // Once as it is, to find a recessive bit in the middle of the data.
    let mut steps = can_frames_stimulus(&[("a", frame)], bit);
    quiet(&mut steps);
    steps.extend(std::iter::repeat_n(vec![("noise", 1)], 40 * bit));
    let values = run(&top, &steps);
    let start = values
        .windows(2)
        .position(|pair| pair[0]["bus"] == 1 && pair[1]["bus"] == 0)
        .unwrap()
        + 1;
    // The 33rd bit of the data, past the header's 19 and its stuff bits:
    // the start of a recessive bit, half way into the data.
    let from = start + (19 + 32) * bit;
    let at = (from..from + 4 * bit)
        .find(|cycle| {
            values[cycle - 1]["bus"] == 0 && (*cycle..cycle + bit).all(|at| values[at]["bus"] == 1)
        })
        .unwrap();
    // Then again with that bit hit.
    for step in &mut steps[at + 2..at + bit - 2] {
        step.retain(|(name, _)| *name != "noise");
        step.push(("noise", 0));
    }
    let values = run(&top, &steps);
    for node in ["b", "c"] {
        let pin = format!("rx_valid_{node}");
        assert!(
            values.iter().all(|each| each[pin.as_str()] == 0),
            "{node} took a frame with its CRC wrong"
        );
    }
    let done: Vec<u64> = values
        .iter()
        .filter(|each| each["tx_done_a"] == 1)
        .map(|each| each["acked_a"])
        .collect();
    assert_eq!(done, [0], "a done, not acknowledged");
    println!(
        "can frames: one hit on the bus, its CRC wrong at both receivers, not acknowledged nor taken, the same as Verilog under Icarus"
    );
}

// ---- P4c: arbitration ----

impl Frame {
    /// The bits it is arbitrated by, in order: the identifier, RTR and IDE
    /// standard; the base identifier, SRR, IDE, the rest and RTR extended.
    /// The least, as a sequence, wins: dominant is 0.
    fn arbitration(&self) -> Vec<u64> {
        let bits =
            |value: u32, count: u32| (0..count).rev().map(move |at| u64::from(value >> at & 1));
        if self.ext {
            let id = self.id & 0x1fff_ffff;
            bits(id >> 18, 11)
                .chain([1, 1])
                .chain(bits(id & 0x3_ffff, 18))
                .chain([u64::from(self.rtr)])
                .collect()
        } else {
            bits(self.id & 0x7ff, 11)
                .chain([u64::from(self.rtr), 0])
                .collect()
        }
    }
}

/// Sends groups of frames, each group at once, and checks: the frames of
/// a group on the bus in the order of their arbitration; at each node the
/// frames of the others received, in that order; each sender done once a
/// frame, acknowledged, having lost once to each frame of its group before
/// its own.
fn can_groups_check(
    name: &'static str,
    nodes: &[&'static str],
    setting: [u64; 4],
    groups: &[Vec<(&'static str, Frame)>],
) -> usize {
    let [brp, seg1, seg2, _] = setting;
    let bit = (brp * (1 + seg1 + seg2)) as usize;
    let values = run(
        &can_bus_top(name, nodes, setting),
        &can_groups_stimulus(groups, bit),
    );
    let mut order: Vec<(&'static str, Frame)> = Vec::new();
    let mut losses: BTreeMap<&str, usize> = BTreeMap::new();
    for group in groups {
        let mut sorted = group.clone();
        sorted.sort_by_key(|(_, frame)| frame.arbitration());
        for (rank, (node, _)) in sorted.iter().enumerate() {
            *losses.entry(node).or_default() += rank;
        }
        order.extend(sorted);
    }
    let on_bus: Vec<Frame> = order.iter().map(|(_, frame)| frame.received()).collect();
    assert_eq!(
        can_on_the_wires(&values, bit),
        on_bus,
        "{name}: on the wires, in the order of arbitration"
    );
    for node in nodes {
        let pin = |pin: &str| -> String { format!("{pin}_{node}") };
        let received: Vec<Frame> = values
            .iter()
            .filter(|each| each[pin("rx_valid").as_str()] == 1)
            .map(|each| Frame {
                id: each[pin("rx_id").as_str()] as u32,
                ext: each[pin("rx_ext").as_str()] == 1,
                rtr: each[pin("rx_rtr").as_str()] == 1,
                dlc: each[pin("rx_dlc").as_str()] as u8,
                data: each[pin("rx_data").as_str()],
            })
            .collect();
        let others: Vec<Frame> = order
            .iter()
            .filter(|(by, _)| by != node)
            .map(|(_, frame)| frame.received())
            .collect();
        assert_eq!(received, others, "{name}: received at {node}");
        let done: Vec<u64> = values
            .iter()
            .filter(|each| each[pin("tx_done").as_str()] == 1)
            .map(|each| each[pin("acked").as_str()])
            .collect();
        let sent = order.iter().filter(|(by, _)| by == node).count();
        assert_eq!(
            done,
            vec![1; sent],
            "{name}: {node} done, acknowledged, once a frame"
        );
        let lost = values
            .iter()
            .filter(|each| each[pin("lost").as_str()] == 1)
            .count();
        assert_eq!(
            lost,
            losses.get(node).copied().unwrap_or(0),
            "{name}: {node} lost once to each frame before its own"
        );
    }
    order.len()
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn can_arbitration_won_and_lost() {
    let frame = |id: u32, ext: bool, rtr: bool| Frame {
        id,
        ext,
        rtr,
        dlc: 2,
        data: 0xa55a_0000_0000_0000 ^ u64::from(id) << 32,
    };
    let mut groups: Vec<Vec<(&'static str, Frame)>> = vec![
        // Identifiers apart at the first bit, and at the last.
        vec![
            ("a", frame(0x400, false, false)),
            ("b", frame(0x000, false, false)),
        ],
        vec![
            ("a", frame(0x123, false, false)),
            ("b", frame(0x122, false, false)),
        ],
        // Three at once.
        vec![
            ("a", frame(0x300, false, false)),
            ("b", frame(0x100, false, false)),
            ("c", frame(0x200, false, false)),
        ],
        // The same identifier: data before remote.
        vec![
            ("a", frame(0x2aa, false, true)),
            ("b", frame(0x2aa, false, false)),
        ],
        // Standard before extended with its base: RTR dominant before SRR.
        vec![
            ("a", frame(0x155 << 18 | 0x1234, true, false)),
            ("b", frame(0x155, false, false)),
        ],
        // And remote standard before extended: IDE dominant.
        vec![
            ("a", frame(0x155 << 18, true, false)),
            ("b", frame(0x155, false, true)),
        ],
        // Extended, apart in the last 18 bits, and at RTR.
        vec![
            ("a", frame(0x0ab_cdef, true, false)),
            ("b", frame(0x0ab_cdee, true, false)),
        ],
        vec![
            ("a", frame(0x1555_5555, true, false)),
            ("b", frame(0x1555_5555, true, true)),
        ],
    ];
    // And groups of three at random.
    let mut rng = Rng(14);
    for _ in 0..6 {
        let pick = |rng: &mut Rng| {
            let ext = rng.next() & 1 == 1;
            Frame {
                id: rng.next() as u32 & 0x1fff_ffff,
                ext,
                rtr: rng.next() & 3 == 0,
                dlc: (rng.next() % 9) as u8,
                data: rng.next(),
            }
        };
        groups.push(vec![
            ("a", pick(&mut rng)),
            ("b", pick(&mut rng)),
            ("c", pick(&mut rng)),
        ]);
    }
    let count = can_groups_check("can_arbitration", &["a", "b", "c"], [1, 5, 2, 1], &groups);
    println!(
        "can arbitration: {count} frames in {} groups sent at once, on the bus in the order of their arbitration, each loser receiving the winner's and sending its own after, the same as Verilog under Icarus",
        groups.len()
    );
}
