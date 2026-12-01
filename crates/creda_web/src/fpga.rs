//! The FPGA beside the simulation, in the page: a run's cycles taken from
//! its VCD for the agent to replay on an F2, and what the F2 read
//! compared with the run, by the same code as `creda aws session compare`.

use creda_fpga::compare::{both_vcd, compare, comparison_json, cycles_json, readings_of, vectors};
use creda_wave::vcd::Vcd;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

fn vectors_of(
    vcd_text: &str,
    map_json: &str,
    scope: &str,
) -> Result<creda_fpga::compare::Vectors, String> {
    let vcd = Vcd::parse(vcd_text).map_err(|error| format!("the run: {error}"))?;
    let map: Value = serde_json::from_str(map_json).map_err(|error| format!("the map: {error}"))?;
    let scope = Some(scope).filter(|scope| !scope.is_empty());
    vectors(&vcd, &map, scope, None)
}

/// A run's cycles, as the agent's `replay` takes them, with how many,
/// the clock and where the design was found: `{"inputs", "cycles",
/// "count", "clock", "scope"}`; or `{"error"}`.
#[wasm_bindgen]
pub fn fpga_cycles(vcd_text: &str, map_json: &str, scope: &str) -> String {
    match vectors_of(vcd_text, map_json, scope) {
        Ok(vectors) => {
            let mut said = cycles_json(&vectors);
            said["count"] = json!(vectors.cycles.len());
            said["clock"] = json!(vectors.clock);
            said["scope"] = json!(vectors.scope);
            said.to_string()
        }
        Err(error) => json!({"error": error}).to_string(),
    }
}

/// What the F2 read (the agent's `replay` answer) compared with the run:
/// `{"cycles", "bits", "differing", "same", "first", "both"}`, `both`
/// the two runs as one VCD; or `{"error"}`.
#[wasm_bindgen]
pub fn fpga_compare(vcd_text: &str, map_json: &str, scope: &str, readings_json: &str) -> String {
    let said = || -> Result<Value, String> {
        let vectors = vectors_of(vcd_text, map_json, scope)?;
        let readings: Value = serde_json::from_str(readings_json)
            .map_err(|error| format!("the readings: {error}"))?;
        let readings = readings_of(&vectors.outputs, &readings)?;
        let mut said = comparison_json(&compare(&vectors, &readings));
        said["both"] = json!(both_vcd(&vectors, &readings)?);
        Ok(said)
    };
    said()
        .unwrap_or_else(|error| json!({"error": error}))
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESIGN: &str =
        "module t (input clk, input a, output reg q); always @(posedge clk) q <= a; endmodule";

    fn map() -> String {
        creda_fpga::stand::Stand::new(&[("t.v".to_owned(), DESIGN.to_owned())], None)
            .unwrap()
            .map
            .to_string()
    }

    /// The page's own run: scope the top's name; a rises at 10, 20, 30.
    const RUN: &str = "$timescale 1ns $end\n$scope module t $end\n$var wire 1 ! clk $end\n$var wire 1 \" a $end\n$var wire 1 # q $end\n$upscope $end\n$enddefinitions $end\n#0\n0!\n1\"\nx#\n#10\n1!\n#15\n0!\n1#\n0\"\n#20\n1!\n#25\n0!\n0#\n#30\n1!\n";

    #[test]
    fn a_runs_cycles_and_the_fpgas_compared() {
        let cycles: Value = serde_json::from_str(&fpga_cycles(RUN, &map(), "")).unwrap();
        assert_eq!(
            cycles,
            json!({"inputs": ["a"], "cycles": [["0x1"], ["0x0"], ["0x0"]], "count": 3, "clock": "clk", "scope": "t"})
        );
        // The F2 gives q one cycle late at the last: found there.
        let same: Value = serde_json::from_str(&fpga_compare(
            RUN,
            &map(),
            "",
            r#"{"outputs": ["q"], "cycles": [["0x0"], ["0x1"], ["0x0"]]}"#,
        ))
        .unwrap();
        assert_eq!(
            (
                same["same"].as_bool(),
                same["bits"].as_u64(),
                same["cycles"].as_u64()
            ),
            (Some(true), Some(2), Some(3))
        );
        assert!(same["both"].as_str().unwrap().contains("fpga"));
        let differs: Value = serde_json::from_str(&fpga_compare(
            RUN,
            &map(),
            "",
            r#"{"outputs": ["q"], "cycles": [["0x0"], ["0x1"], ["0x1"]]}"#,
        ))
        .unwrap();
        assert_eq!(
            differs["first"],
            json!([{"cycle": 2, "time": 30, "output": "q", "simulation": "0", "fpga": "1"}])
        );
        // Where the design is not.
        let error: Value = serde_json::from_str(&fpga_cycles(RUN, &map(), "tb.dut")).unwrap();
        assert_eq!(
            error["error"],
            "the run has no `tb.dut.clk`: is `tb.dut` where the design is in it?"
        );
    }
}
