//! CReda as a WebAssembly module, for the browser and for Node.
//!
//! Everything goes in and out as text: the netlist as Yosys JSON, the
//! reference and the result as VCD. The work is done by the same code the
//! `creda` command uses, so both give the same bytes.

use creda_core::elab::elaborate;
use creda_sim::{Delay, Engine, Options, PowerUp};
use creda_wave::replay::{self, Job, Outcome};
use creda_wave::vcd::Vcd;
use wasm_bindgen::prelude::*;

/// How to run a simulation. Each field takes the words the `creda`
/// command takes for the option of the same name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Setup<'a> {
    /// Path of the design instance inside the reference, such as `tb.dut`.
    pub scope: &'a str,
    /// `event`, `level` or `fast`.
    pub engine: &'a str,
    /// `x` or `zero`.
    pub power_up: &'a str,
    /// `zero` or `unit`.
    pub delay: &'a str,
    /// Snapshot, run ahead and return this many times along the way.
    pub rewinds: u32,
}

/// Replays `reference_vcd` on `netlist_json`. Returns the waveforms as VCD
/// text if `record`, and the outcome.
pub fn run(
    netlist_json: &str,
    reference_vcd: &str,
    setup: Setup,
    record: bool,
    compare: bool,
) -> Result<(String, Outcome), String> {
    let word = |what: &str, given: &str, known: [&str; 2]| -> Result<bool, String> {
        match known.iter().position(|&each| each == given) {
            Some(index) => Ok(index == 1),
            None => Err(format!(
                "{what} must be `{}` or `{}`, not `{given}`",
                known[0], known[1]
            )),
        }
    };
    let options = Options {
        engine: match setup.engine {
            "event" => Engine::Event,
            "level" => Engine::Level,
            "fast" => Engine::Fast,
            other => {
                return Err(format!(
                    "engine must be `event`, `level` or `fast`, not `{other}`"
                ));
            }
        },
        power_up: if word("power-up", setup.power_up, ["x", "zero"])? {
            PowerUp::Zero
        } else {
            PowerUp::X
        },
        delay: if word("delay", setup.delay, ["zero", "unit"])? {
            Delay::Unit
        } else {
            Delay::Zero
        },
    };
    let design = creda_hdl::yosys_json::read(netlist_json, None).map_err(|e| e.to_string())?;
    let netlist = elaborate(&design).map_err(|e| e.to_string())?;
    let reference = Vcd::parse(reference_vcd).map_err(|e| e.to_string())?;
    let job = Job {
        netlist: &netlist,
        reference: &reference,
        scope: setup.scope,
        options,
        compare,
        rewinds: setup.rewinds,
    };
    let mut waves = Vec::new();
    let outcome = replay::run(&job, record.then_some(&mut waves))?;
    let waves = String::from_utf8(waves).map_err(|e| e.to_string())?;
    Ok((waves, outcome))
}

/// Simulates a netlist, driving its inputs from a reference VCD, and
/// returns the waveforms of every named signal as VCD text.
#[wasm_bindgen]
pub fn simulate(
    netlist_json: &str,
    reference_vcd: &str,
    scope: &str,
    engine: &str,
    power_up: &str,
    delay: &str,
    rewinds: u32,
) -> Result<String, JsError> {
    let setup = Setup {
        scope,
        engine,
        power_up,
        delay,
        rewinds,
    };
    let (waves, _) =
        run(netlist_json, reference_vcd, setup, true, false).map_err(|e| JsError::new(&e))?;
    Ok(waves)
}

/// Simulates as [`simulate`] does and compares every named signal with
/// the reference at every instant. Returns a one line summary, or fails
/// with a description of the first difference.
#[wasm_bindgen]
pub fn compare(
    netlist_json: &str,
    reference_vcd: &str,
    scope: &str,
    engine: &str,
    power_up: &str,
) -> Result<String, JsError> {
    let setup = Setup {
        scope,
        engine,
        power_up,
        delay: "zero",
        rewinds: 0,
    };
    let (_, outcome) =
        run(netlist_json, reference_vcd, setup, false, true).map_err(|e| JsError::new(&e))?;
    match outcome.mismatch {
        Some(mismatch) => Err(JsError::new(&mismatch.to_string())),
        None => Ok(format!(
            "match: {} signals at {} instants, to time {}",
            outcome.compared, outcome.instants, outcome.last_time
        )),
    }
}

/// Runs a program on the PicoRV32 reference core with a memory modeled
/// here and no waveforms, as `creda bench` does, and returns what it
/// printed: the program's outputs, how it ended, and the cycle count.
/// The caller times it.
#[wasm_bindgen]
pub fn bench_picorv32(
    netlist_json: &str,
    program_hex: &str,
    loops: u32,
    engine: &str,
) -> Result<String, JsError> {
    bench(netlist_json, program_hex, loops, engine).map_err(|e| JsError::new(&e))
}

fn bench(
    netlist_json: &str,
    program_hex: &str,
    loops: u32,
    engine: &str,
) -> Result<String, String> {
    let engine = match engine {
        "event" => Engine::Event,
        "level" => Engine::Level,
        "fast" => Engine::Fast,
        other => {
            return Err(format!(
                "engine must be `event`, `level` or `fast`, not `{other}`"
            ));
        }
    };
    let design = creda_hdl::yosys_json::read(netlist_json, None).map_err(|e| e.to_string())?;
    let netlist = elaborate(&design).map_err(|e| e.to_string())?;
    let program = creda_sim::bench::parse_hex(program_hex)?;
    let options = Options {
        engine,
        ..Options::default()
    };
    let run = creda_sim::bench::run_picorv32(&netlist, options, &program, loops, u64::MAX)?;
    let mut report: String = run
        .outputs
        .iter()
        .map(|word| format!("OUT {word:08x}\n"))
        .collect();
    report.push_str(if run.trapped {
        "TRAP\n"
    } else {
        "RAN OUT OF CYCLES\n"
    });
    report.push_str(&format!("CYCLES {}\n", run.cycles));
    Ok(report)
}

/// The colors of the test pattern, which the browser test looks for.
pub const PATTERN_BACKGROUND: &str = "#101418";
pub const PATTERN_GRID: &str = "#26303a";
pub const PATTERN_BLOCK: &str = "#1f6feb";

/// Draws a fixed pattern: a grid every 20 pixels, and a filled block from
/// (40, 40) to (160, 120). It shows that Rust is drawing on the page's
/// canvas, and gives the browser test something exact to look for. The
/// schematic view replaces it.
#[wasm_bindgen]
pub fn draw_test_pattern(context: &web_sys::CanvasRenderingContext2d, width: f64, height: f64) {
    context.set_fill_style_str(PATTERN_BACKGROUND);
    context.fill_rect(0.0, 0.0, width, height);

    context.set_stroke_style_str(PATTERN_GRID);
    context.set_line_width(1.0);
    context.begin_path();
    // Half a pixel in, so a one pixel line covers one row of pixels.
    let mut x = 0.5;
    while x < width {
        context.move_to(x, 0.0);
        context.line_to(x, height);
        x += 20.0;
    }
    let mut y = 0.5;
    while y < height {
        context.move_to(0.0, y);
        context.line_to(width, y);
        y += 20.0;
    }
    context.stroke();

    context.set_fill_style_str(PATTERN_BLOCK);
    context.fill_rect(40.0, 40.0, 120.0, 80.0);
}

/// The version of this build.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INVERTER: &str = r#"{ "modules": { "inv": {
      "ports": { "a": { "direction": "input", "bits": [ 2 ] }, "y": { "direction": "output", "bits": [ 3 ] } },
      "cells": { "n": { "hide_name": 0, "type": "$not",
        "parameters": { "A_SIGNED": "0", "A_WIDTH": "1", "Y_WIDTH": "1" },
        "port_directions": { "A": "input", "Y": "output" },
        "connections": { "A": [ 2 ], "Y": [ 3 ] } } },
      "netnames": { "a": { "hide_name": 0, "bits": [ 2 ] }, "y": { "hide_name": 0, "bits": [ 3 ] } }
    } } }"#;

    const REFERENCE: &str = "$timescale 1ns $end\n$scope module tb $end\n$scope module dut $end\n\
        $var wire 1 ! a $end\n$var wire 1 \" y $end\n$upscope $end\n$upscope $end\n\
        $enddefinitions $end\n#0\nx!\nx\"\n#10\n0!\n1\"\n#20\n1!\n0\"\n";

    const SETUP: Setup = Setup {
        scope: "tb.dut",
        engine: "event",
        power_up: "x",
        delay: "zero",
        rewinds: 0,
    };

    #[test]
    fn simulates_and_compares() {
        let (waves, outcome) = run(INVERTER, REFERENCE, SETUP, true, true).unwrap();
        assert!(outcome.mismatch.is_none());
        assert_eq!(
            (outcome.compared, outcome.instants, outcome.last_time),
            (2, 3, 20)
        );
        assert!(
            waves.contains("$scope module inv $end") && waves.contains("#20\n"),
            "{waves}"
        );

        // Both engines, and rewinds, write the same bytes.
        for setup in [
            Setup {
                engine: "level",
                ..SETUP
            },
            Setup {
                engine: "fast",
                ..SETUP
            },
            Setup {
                rewinds: 3,
                ..SETUP
            },
        ] {
            assert_eq!(
                run(INVERTER, REFERENCE, setup, true, false).unwrap().0,
                waves,
                "{setup:?}"
            );
        }
        // Nothing is written unless asked for.
        assert_eq!(run(INVERTER, REFERENCE, SETUP, false, true).unwrap().0, "");
    }

    #[test]
    fn bench_refuses_what_is_not_the_reference_core() {
        let error = bench(INVERTER, "00000013", 1, "fast").unwrap_err();
        assert!(error.contains("no port `clk`"), "{error}");
        assert!(
            bench(INVERTER, "xyz", 1, "fast")
                .unwrap_err()
                .contains("hexadecimal")
        );
        assert!(
            bench(INVERTER, "13", 1, "quick")
                .unwrap_err()
                .contains("engine must be")
        );
    }

    #[test]
    fn refuses_unknown_words_and_bad_input() {
        let error = run(
            INVERTER,
            REFERENCE,
            Setup {
                engine: "quick",
                ..SETUP
            },
            true,
            false,
        )
        .unwrap_err();
        assert_eq!(
            error,
            "engine must be `event`, `level` or `fast`, not `quick`"
        );
        let error = run(
            INVERTER,
            REFERENCE,
            Setup {
                engine: "level",
                delay: "unit",
                ..SETUP
            },
            true,
            false,
        );
        assert!(
            error
                .unwrap_err()
                .contains("only the event engine has a delay model")
        );
        assert!(
            run("{", REFERENCE, SETUP, true, false)
                .unwrap_err()
                .contains("not a Yosys JSON netlist")
        );
        let error = run(
            INVERTER,
            REFERENCE,
            Setup {
                scope: "tb.other",
                ..SETUP
            },
            true,
            false,
        )
        .unwrap_err();
        assert!(error.contains("no signal `tb.other.a`"), "{error}");
    }
}
