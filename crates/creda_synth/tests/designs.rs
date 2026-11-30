//! Designs made into netlists by CReda, without Yosys, against what
//! Yosys makes of them: the designs of `tests/designs` simulated against
//! Icarus's references (made from Yosys's netlist), every signal at every
//! instant; and Yosys proving CReda's netlist the same as its own.
//!
//! These need what `cargo xtask ref` builds and Yosys, so a plain
//! `cargo test` leaves them out; `cargo xtask ci` runs them.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_core::elab::elaborate;
use creda_core::ir::Design;
use creda_sim::{Options, PowerUp};
use creda_wave::replay::{Job, run};
use creda_wave::vcd::Vcd;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The sources of a folder of `tests/`, testbenches left out.
fn sources(dir: &Path) -> Vec<(String, String)> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "v"))
        .filter(|path| {
            !path
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("tb")
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .map(|path| {
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                std::fs::read_to_string(&path).unwrap(),
            )
        })
        .collect()
}

pub fn made(dir: &Path, top: Option<&str>) -> Design {
    creda_synth::synthesize(&sources(dir), top)
        .unwrap_or_else(|problems| panic!("{}: {}", dir.display(), problems.join("\n")))
}

/// The designs with no blocks of statements: what V5 reads.
/// The designs of `tests/designs` but picorv32, which has its own test.
const CONTINUOUS: &[&str] = &[
    "alu",
    "alu_demo",
    "clocks",
    "counter",
    "crossing",
    "detector",
    "everything",
    "fsm",
    "hier",
    "initvals",
    "latches",
    "levels",
    "loop_sr",
    "memories",
    "mini_alu",
    "muxes",
    "parts",
    "regfile",
    "tribus",
    "two_clocks",
    "vblock",
    "wide",
];

#[test]
#[ignore = "needs `cargo xtask ref`"]
fn continuous_designs_simulate_as_icarus_ran_yosyss_netlist() {
    for name in CONTINUOUS {
        let design = made(&root().join("tests/designs").join(name), Some(name));
        // As kept in a project: written as Yosys's JSON, and read back.
        let json = creda_hdl::yosys_json::write(&design, "creda");
        let design = creda_hdl::yosys_json::read(&json, None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        // Read, its wires are numbered as they come; then the same each time.
        let again = creda_hdl::yosys_json::write(&design, "creda");
        let read_again = creda_hdl::yosys_json::read(&again, None).unwrap();
        assert!(
            creda_hdl::yosys_json::write(&read_again, "creda") == again,
            "{name}: written, read and written again, not the same"
        );
        let netlist = elaborate(&design).unwrap_or_else(|error| panic!("{name}: {error}"));
        for (file, power_up) in [("ref.vcd", PowerUp::X), ("ref_zero.vcd", PowerUp::Zero)] {
            let path = root().join("target/ref").join(name).join(file);
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("run `cargo xtask ref {name}`: {}", path.display()));
            let reference = Vcd::parse(&text).unwrap();
            let job = Job {
                netlist: &netlist,
                reference: &reference,
                scope: "tb.dut",
                options: Options {
                    power_up,
                    ..Options::default()
                },
                compare: true,
                rewinds: 0,
            };
            let outcome = run(&job, None::<&mut Vec<u8>>)
                .unwrap_or_else(|error| panic!("{name} {file}: {error}"));
            if let Some(mismatch) = &outcome.mismatch {
                panic!("{name} {file}: {mismatch}");
            }
            assert!(
                outcome.compared > 0 && outcome.instants > 5,
                "{name} {file}: {} compared over {} instants",
                outcome.compared,
                outcome.instants
            );
            eprintln!(
                "{name} {file}: {} signals at {} instants, the same",
                outcome.compared, outcome.instants
            );
        }
    }
}

/// Nets a proof may leave unproven, each with why.
///
/// - `everything`: the `next` of the CAN controllers' state machines,
///   whose choices Yosys's `opt_dff` rewrites where it pulls out the state
///   flop's enable, where they are, a choice reached only when the flop
///   keeps its value: CReda rewrites some of those choices otherwise.
///   The flops are proved the same, and `next` is the reference's at
///   every instant of the replay.
fn accepted(name: &str) -> &'static [&'static str] {
    match name {
        "everything" => &["u_can_a.next", "u_can_b.next"],
        _ => &[],
    }
}

/// Yosys's proof that CReda's netlist of `sources` (written as Yosys's
/// cells) does what Yosys's own netlist of them does.
pub fn proved(name: &str, dir: &Path, top: &str) -> Result<(), String> {
    let design = made(dir, Some(top));
    let out = root().join("target/synth").join(name);
    std::fs::create_dir_all(&out).unwrap();
    let mut netlist = String::new();
    for module in &design.modules {
        netlist.push_str(
            &creda_hdl::verilog::write_module(module).map_err(|error| error.to_string())?,
        );
        netlist.push('\n');
    }
    let mine = out.join("creda.v");
    std::fs::write(&mine, &netlist).unwrap();
    let originals: Vec<String> = sources(dir)
        .iter()
        .map(|(file, _)| dir.join(file).display().to_string())
        .collect();
    let ours = &design.modules[design.top].name;
    let escaped = if ours.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        ours.clone()
    } else {
        format!("\\{ours}")
    };
    let script = format!(
        "read_verilog -sv {gold}; hierarchy -check -top {top}; script {elab}; flatten; memory_map; opt_clean; rename {top} gold; design -stash gold; \
         read_verilog -icells {gate}; hierarchy -top {escaped}; flatten; memory_map; opt_clean; rename {escaped} gate; design -stash gate; \
         design -copy-from gold -as gold gold; design -copy-from gate -as gate gate; \
         equiv_make gold gate equiv; hierarchy -top equiv; async2sync; equiv_simple -seq 5; equiv_induct -seq 5; equiv_status",
        gold = originals.join(" "),
        gate = mine.display(),
        elab = root().join("scripts/elab.ys").display(),
    );
    let run = Command::new("timeout")
        .args(["900", "yosys", "-p", &script])
        .output()
        .expect("yosys must be installed");
    let said = String::from_utf8_lossy(&run.stdout).into_owned();
    // Unproven: each the net Yosys names, as `\\name_gold [bit]`.
    let unproven: Vec<String> = said
        .lines()
        .filter(|line| line.trim_start().starts_with("Unproven $equiv"))
        .filter_map(|line| line.split_whitespace().nth(3))
        .map(|net| {
            net.trim_start_matches('\\')
                .trim_end_matches("_gold")
                .to_owned()
        })
        .collect();
    let left: Vec<&String> = unproven
        .iter()
        .filter(|net| !accepted(name).contains(&net.as_str()))
        .collect();
    if run.status.success() && left.is_empty() {
        Ok(())
    } else if run.status.success() {
        Err(format!("unproven: {left:?}"))
    } else {
        Err(format!(
            "{}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        ))
    }
}

#[test]
#[ignore = "needs Yosys"]
fn yosys_proves_the_continuous_designs_the_same() {
    // A loop of gates cannot be proved by induction, and Yosys's prover
    // has no model of a tristate buffer: those are simulated.
    for name in CONTINUOUS
        .iter()
        .filter(|name| !matches!(**name, "loop_sr" | "tribus" | "parts"))
    {
        proved(name, &root().join("tests/designs").join(name), name)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

#[test]
#[ignore = "needs Yosys"]
fn yosys_proves_the_designs_made_for_this_the_same() {
    for name in ["arith", "structure", "blocks", "resetmem"] {
        proved(name, &root().join("tests/synth").join(name), name)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

/// A small generator of numbers, the same each run.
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

/// Random inputs through a design both ways: Icarus running its Verilog,
/// and CReda's simulator running CReda's netlist of it. Every output,
/// bit for bit, at every vector.
fn simulated_alike(name: &str, dir: &Path, vectors: usize, unknowns: bool) {
    use creda_core::value::Value;
    let design = made(dir, Some(name));
    let netlist = elaborate(&design).unwrap_or_else(|error| panic!("{name}: {error}"));
    let mut sim = creda_sim::Sim::new(&netlist, Options::default()).unwrap();
    let ins: Vec<&creda_core::netlist::TopPort> = netlist
        .ports
        .iter()
        .filter(|port| port.dir == creda_core::ir::Dir::In)
        .collect();
    let outs: Vec<&creda_core::netlist::TopPort> = netlist
        .ports
        .iter()
        .filter(|port| port.dir == creda_core::ir::Dir::Out)
        .collect();
    let mut rng = Rng(7);
    let mut bench = String::from("module tb;\n");
    // Every input 0 from the start, on both sides: a clock that came out
    // of X would be an edge to a Verilog array (Yosys writes a memory as
    // one) and not to a memory cell.
    for port in &ins {
        bench.push_str(&format!(
            "  reg [{}:0] {} = 0;\n",
            port.width - 1,
            port.name
        ));
        sim.poke(port.signal.unwrap(), Value::zeros(port.width));
    }
    sim.settle().unwrap();
    for port in &outs {
        bench.push_str(&format!("  wire [{}:0] {};\n", port.width - 1, port.name));
    }
    let names: Vec<String> = netlist
        .ports
        .iter()
        .map(|port| format!(".{0}({0})", port.name))
        .collect();
    bench.push_str(&format!(
        "  {name} dut ({});\n  initial begin\n",
        names.join(", ")
    ));
    // Data first, then what does not wait for a clock, then clocks: each
    // its own instant, so no edge races the data it takes.
    let stage = |port: &&creda_core::netlist::TopPort| -> u8 {
        match edges(&design, &design.modules[design.top].name).get(&port.name) {
            Some(true) => 2,
            Some(false) => 1,
            None => 0,
        }
    };
    let mut ins = ins;
    ins.sort_by_key(|port| stage(port));
    let mut ours = String::new();
    for _ in 0..vectors {
        let mut last = 0;
        for port in &ins {
            if stage(port) != last {
                last = stage(port);
                sim.settle().unwrap();
                bench.push_str("    #1;\n");
            }
            // Now and then all X, so the cells are tried with it.
            // Clocks stay known: one out of X is an edge to a Verilog
            // array and not to a memory cell.
            if unknowns && stage(port) != 2 && rng.next().is_multiple_of(12) {
                let unknown = Value::filled(port.width, creda_core::value::Bit::X);
                sim.poke(port.signal.unwrap(), unknown);
                bench.push_str(&format!("    {} = {}'bx;\n", port.name, port.width));
                continue;
            }
            let value = rng.next()
                & if port.width >= 64 {
                    u64::MAX
                } else {
                    (1 << port.width) - 1
                };
            sim.poke(port.signal.unwrap(), Value::from_u64(port.width, value));
            bench.push_str(&format!("    {} = {}'d{value};\n", port.name, port.width));
        }
        sim.settle().unwrap();
        let shown: Vec<String> = outs
            .iter()
            .map(|port| {
                let net = netlist
                    .nets
                    .iter()
                    .find(|net| net.name == port.name)
                    .unwrap();
                format!("{}", sim.read(&net.parts))
            })
            .collect();
        ours.push_str(&shown.join(" "));
        ours.push('\n');
        let form = vec!["%b"; outs.len()].join(" ");
        let args: Vec<&str> = outs.iter().map(|port| port.name.as_str()).collect();
        bench.push_str(&format!(
            "    #1 $display(\"{form}\", {});\n",
            args.join(", ")
        ));
    }
    bench.push_str("  end\nendmodule\n");
    let out = root().join("target/synth").join(if unknowns {
        format!("{name}_x")
    } else {
        name.to_owned()
    });
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("tb.v"), &bench).unwrap();
    // Icarus runs Yosys's netlist of it, as the references do: what an X
    // does in a design is what the cells make of it.
    let originals: Vec<String> = sources(dir)
        .iter()
        .map(|(file, _)| dir.join(file).display().to_string())
        .collect();
    let netlist_v = out.join("yosys.v");
    let script = format!(
        "read_verilog -sv {}; hierarchy -check -top {name}; script {}; write_verilog -noexpr -norename {}",
        originals.join(" "),
        root().join("scripts/elab.ys").display(),
        netlist_v.display()
    );
    let made = Command::new("yosys")
        .args(["-q", "-p", &script])
        .output()
        .expect("yosys must be installed");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let datdir = Command::new("yosys-config")
        .arg("--datdir")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|_| "/usr/share/yosys".into());
    let files: Vec<PathBuf> = vec![
        out.join("tb.v"),
        netlist_v,
        Path::new(&datdir).join("simlib.v"),
    ];
    let built = out.join("tb.vvp");
    let compile = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&built)
        .args(&files)
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new("vvp").arg("-n").arg(&built).output().unwrap();
    let theirs: String = String::from_utf8_lossy(&run.stdout)
        .lines()
        .filter(|line| !line.contains("$finish"))
        .map(|line| format!("{line}\n"))
        .collect();
    for (number, (mine, icarus)) in ours.lines().zip(theirs.lines()).enumerate() {
        // With inputs X, what two netlists know can differ: Yosys's own
        // simplifications know more of some bits. Where both know, the same.
        let agree = if unknowns {
            mine.len() == icarus.len()
                && mine
                    .chars()
                    .zip(icarus.chars())
                    .all(|(a, b)| a == b || !matches!(a, '0' | '1') || !matches!(b, '0' | '1'))
        } else {
            mine == icarus
        };
        assert!(
            agree,
            "{name}: vector {number}{}: outputs {:?}\n  CReda:  {mine}\n  Icarus: {icarus}",
            if unknowns {
                ", inputs X now and then"
            } else {
                ""
            },
            outs.iter().map(|port| &port.name).collect::<Vec<_>>()
        );
    }
    assert_eq!(ours.lines().count(), vectors, "{name}");
    assert_eq!(theirs.lines().count(), vectors, "{name}: Icarus printed");
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn the_designs_made_for_this_simulate_as_icarus_runs_them() {
    for name in ["arith", "structure", "powers", "blocks", "resetmem"] {
        simulated_alike(name, &root().join("tests/synth").join(name), 300, false);
        simulated_alike(name, &root().join("tests/synth").join(name), 300, true);
    }
}

/// The ports of `module` that are a flop's clock (true) or a control that
/// does not wait for one (false), through the modules it places.
fn edges(design: &Design, module: &str) -> std::collections::HashMap<String, bool> {
    use creda_core::ir::BitRef;
    let Some(module) = design.modules.iter().find(|each| each.name == module) else {
        return Default::default();
    };
    let mut found: std::collections::HashMap<BitRef, bool> = Default::default();
    for cell in &module.instances {
        if cell.kind.starts_with('$') {
            for conn in &cell.conns {
                let clock = match conn.port.as_str() {
                    "CLK" | "WR_CLK" | "RD_CLK" => true,
                    "ARST" | "ALOAD" | "SET" | "CLR" => false,
                    _ => continue,
                };
                for bit in &conn.bits {
                    let was = found.entry(*bit).or_insert(clock);
                    *was |= clock;
                }
            }
            continue;
        }
        let inner = edges(design, &cell.kind);
        for conn in &cell.conns {
            if let Some(clock) = inner.get(&conn.port) {
                for bit in &conn.bits {
                    let was = found.entry(*bit).or_insert(*clock);
                    *was |= *clock;
                }
            }
        }
    }
    module
        .ports
        .iter()
        .filter_map(|port| {
            let kinds: Vec<bool> = port
                .bits
                .iter()
                .filter_map(|bit| found.get(bit).copied())
                .collect();
            (!kinds.is_empty()).then(|| (port.name.clone(), kinds.iter().any(|clock| *clock)))
        })
        .collect()
}

/// picorv32 made by CReda, running the programs of its testbenches: every
/// signal against Icarus's references of Yosys's netlist, at every instant.
#[test]
#[ignore = "needs `cargo xtask ref picorv32`"]
fn picorv32_runs_its_programs_as_icarus_ran_yosyss_netlist() {
    let dir = root().join("tests/designs/picorv32");
    let text = std::fs::read_to_string(dir.join("picorv32.v")).unwrap();
    let design = creda_synth::synthesize(&[("picorv32.v".into(), text)], Some("picorv32"))
        .unwrap_or_else(|problems| panic!("{}", problems.join("\n")));
    let netlist = elaborate(&design).unwrap();
    for bench in ["", "_rv32i", "_bench"] {
        for (power, power_up) in [("", PowerUp::X), ("_zero", PowerUp::Zero)] {
            let file = format!("ref{power}{bench}.vcd");
            let path = root().join("target/ref/picorv32").join(&file);
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("run `cargo xtask ref picorv32`: {}", path.display()));
            let reference = Vcd::parse(&text).unwrap();
            let job = Job {
                netlist: &netlist,
                reference: &reference,
                scope: "tb.dut",
                options: Options {
                    power_up,
                    ..Options::default()
                },
                compare: true,
                rewinds: 0,
            };
            let outcome =
                run(&job, None::<&mut Vec<u8>>).unwrap_or_else(|error| panic!("{file}: {error}"));
            if let Some(mismatch) = &outcome.mismatch {
                panic!("picorv32 {file}: {mismatch}");
            }
            assert!(
                outcome.instants > 50,
                "{file}: {} instants",
                outcome.instants
            );
            eprintln!(
                "picorv32 {file}: {} signals at {} instants, the same",
                outcome.compared, outcome.instants
            );
        }
    }
}
