//! A simulation's run replayed on the FPGA's stand-in and compared, cycle
//! by cycle: Icarus's runs of the counter's testbench and of picorv32
//! running every RV32I instruction (from `cargo xtask ref`), the same on
//! the stand-in; a stand-in made to give one wrong bit, found at its cycle.

use std::path::{Path, PathBuf};

use creda_fpga::REG_CYCLES_LOW;
use creda_fpga::compare::{both_vcd, compare, replay, vectors};
use creda_fpga::drive::{Access, Bus, Device};
use creda_fpga::stand::Stand;
use creda_wave::vcd::Vcd;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn design(name: &str) -> Stand {
    let path = root()
        .join("tests/designs")
        .join(name)
        .join(format!("{name}.v"));
    let text = std::fs::read_to_string(&path).unwrap();
    Stand::new(&[(format!("{name}.v"), text)], Some(name)).unwrap()
}

fn reference(name: &str, file: &str) -> Vcd {
    let path = root().join("target/ref").join(name).join(file);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("run `cargo xtask ref {name}`: {}", path.display()));
    Vcd::parse(&text).unwrap()
}

#[test]
#[ignore = "needs `cargo xtask ref counter`"]
fn the_counters_testbench_run_is_the_same_on_the_stand_in() {
    let stand = design("counter");
    let map = stand.map.clone();
    let run = vectors(&reference("counter", "ref.vcd"), &map, Some("tb.dut"), None).unwrap();
    assert_eq!((run.clock.as_str(), run.cycles.len()), ("clk", 261));
    let mut device = Device::new(stand, &map).unwrap();
    let mut seen = Vec::new();
    let readings = replay(&mut device, &run, 100, &mut |done| seen.push(done)).unwrap();
    assert_eq!(seen, [100, 200, 261], "a batch at a time");
    let compared = compare(&run, &readings);
    assert!(compared.same(), "{:?}", compared.first);
    // Before the reset, q is not known: not compared then.
    assert!(
        compared.bits > 250 * 9 && compared.bits < 261 * 9,
        "{}",
        compared.bits
    );
    // The two runs as one VCD, read back: at the end, before the last
    // rise, q at 255 in both.
    let both = Vcd::parse(&both_vcd(&run, &readings).unwrap()).unwrap();
    let mut paths: Vec<&str> = both.vars.iter().map(|var| var.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            "fpga.q",
            "fpga.wrap",
            "simulation.clk",
            "simulation.en",
            "simulation.q",
            "simulation.rst",
            "simulation.wrap"
        ]
    );
    let last = |code: u32| {
        both.changes
            .iter()
            .rev()
            .find(|change| change.code == code)
            .unwrap()
            .value
            .to_string()
    };
    assert_eq!(
        (
            last(both.code("simulation.q").unwrap()),
            last(both.code("fpga.q").unwrap())
        ),
        ("11111111".to_owned(), "11111111".to_owned())
    );
}

/// The stand-in, but for one bit of `q` read at one cycle.
struct Flip {
    stand: Stand,
    offset: u32,
    cycle: u32,
}

impl Bus for Flip {
    fn batch(&mut self, accesses: &[Access]) -> Result<Vec<u32>, String> {
        let mut answers = Vec::new();
        for access in accesses {
            let mut answer = self.stand.batch(&[*access])?[0];
            if *access == Access::Read(self.offset) && self.stand.read(REG_CYCLES_LOW) == self.cycle
            {
                answer ^= 1;
            }
            answers.push(answer);
        }
        Ok(answers)
    }
}

#[test]
#[ignore = "needs `cargo xtask ref counter`"]
fn a_wrong_bit_is_found_at_its_cycle() {
    let stand = design("counter");
    let map = stand.map.clone();
    let offset = map["outputs"][0]["offset"].as_u64().unwrap() as u32;
    assert_eq!(map["outputs"][0]["name"], "q");
    let run = vectors(&reference("counter", "ref.vcd"), &map, Some("tb.dut"), None).unwrap();
    let mut device = Device::new(
        Flip {
            stand,
            offset,
            cycle: 100,
        },
        &map,
    )
    .unwrap();
    let readings = replay(&mut device, &run, 64, &mut |_| {}).unwrap();
    let compared = compare(&run, &readings);
    assert_eq!(
        (compared.same(), compared.differing, compared.first.len()),
        (false, 1, 1)
    );
    let first = &compared.first[0];
    assert_eq!(
        (first.cycle, first.time, first.output.as_str()),
        (100, run.cycles[100].time, "q")
    );
    assert_eq!(
        first.to_string(),
        format!(
            "cycle 100 (time {}): `q` is {} in the simulation, {} on the FPGA",
            first.time, first.simulation, first.fpga
        )
    );
    assert_ne!(first.simulation, first.fpga);
    // In both runs' VCD, the FPGA's q there is the FPGA's.
    let both = Vcd::parse(&both_vcd(&run, &readings).unwrap()).unwrap();
    let at = |path: &str| {
        let code = both.code(path).unwrap();
        both.changes
            .iter()
            .rev()
            .find(|change| change.code == code && change.time < run.cycles[100].time)
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(
        (at("simulation.q"), at("fpga.q")),
        (first.simulation.clone(), first.fpga.clone())
    );
}

#[test]
#[ignore = "needs `cargo xtask ref two_clocks`"]
fn clocks_that_do_not_rise_together_are_refused() {
    let stand = design("two_clocks");
    let error = vectors(
        &reference("two_clocks", "ref.vcd"),
        &stand.map,
        Some("tb.dut"),
        None,
    )
    .unwrap_err();
    assert_eq!(
        error,
        "`two_clocks` has clocks that do not rise together (`clk_a`, `clk_b`): the FPGA gives all one clock"
    );
}

/// An output that follows an input straight through: read before the
/// rise, it is the input given for that cycle, which the design must have
/// been waited for.
#[test]
fn an_output_through_from_an_input_is_read_with_that_input() {
    let source = "module c (input clk, input a, output y, output reg q); assign y = a; always @(posedge clk) q <= a; endmodule";
    let stand = Stand::new(&[("c.v".to_owned(), source.to_owned())], None).unwrap();
    let map = stand.map.clone();
    // a changes at each fall: 1, 0, 1, 1, 0; y with it; q takes it at the
    // rise, and is read a cycle on.
    let mut run = String::from(
        "$timescale 1ns $end\n$scope module c $end\n$var wire 1 ! clk $end\n$var wire 1 \" a $end\n$var wire 1 # y $end\n$var wire 1 $ q $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\n0\"\n0#\nx$\n",
    );
    let a = [1, 0, 1, 1, 0];
    for (at, bit) in a.iter().enumerate() {
        let fall = 10 * at as u64 + 5;
        run.push_str(&format!("#{fall}\n0!\n{bit}\"\n{bit}#\n"));
        // At the rise, q takes a.
        run.push_str(&format!("#{}\n1!\n{bit}$\n", fall + 5));
    }
    let run = vectors(&Vcd::parse(&run).unwrap(), &map, None, None).unwrap();
    assert_eq!(run.cycles.len(), 5);
    let mut device = Device::new(stand, &map).unwrap();
    let readings = replay(&mut device, &run, 3, &mut |_| {}).unwrap();
    let compared = compare(&run, &readings);
    assert!(compared.same(), "{:?}", compared.first);
    assert_eq!(compared.bits, 5 + 4, "y each cycle, q from the second");
}

#[test]
#[ignore = "needs `cargo xtask ref picorv32`"]
fn picorv32_runs_every_rv32i_instruction_the_same_on_the_stand_in() {
    let stand = design("picorv32");
    let map = stand.map.clone();
    let run = vectors(
        &reference("picorv32", "ref_rv32i.vcd"),
        &map,
        Some("tb.dut"),
        None,
    )
    .unwrap();
    let mut device = Device::new(stand, &map).unwrap();
    let readings = replay(&mut device, &run, 256, &mut |_| {}).unwrap();
    let compared = compare(&run, &readings);
    assert!(
        compared.same(),
        "{}",
        compared
            .first
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!(
        "picorv32: {} cycles, {} bits compared, the same",
        compared.cycles, compared.bits
    );
    assert!(compared.cycles > 1000);
}

#[test]
#[ignore = "needs `cargo xtask ref counter`"]
fn a_run_that_does_not_fit_is_said() {
    let stand = design("counter");
    let map = stand.map.clone();
    let run = reference("counter", "ref.vcd");
    // Where the design is not.
    assert_eq!(
        vectors(&run, &map, None, None).unwrap_err(),
        "the run has no `counter.clk`: is `counter` where the design is in it?"
    );
    // At most so many cycles.
    assert_eq!(
        vectors(&run, &map, Some("tb.dut"), Some(10))
            .unwrap()
            .cycles
            .len(),
        10
    );
    // Replayed on another design.
    let run = vectors(&run, &map, Some("tb.dut"), None).unwrap();
    let other = design("alu");
    let other_map = other.map.clone();
    let mut device = Device::new(other, &other_map).unwrap();
    assert!(
        replay(&mut device, &run, 64, &mut |_| {})
            .unwrap_err()
            .contains("its ports differ")
    );
}
