//! The FPGA beside the simulation: a simulation's run of a design (its
//! VCD: a testbench's, or the page's) taken as vectors, one for each rise
//! of the design's clock; replayed on the design behind the wrapper, the
//! FPGA or its stand-in; and compared, cycle by cycle, wherever the
//! simulation knows a bit.
//!
//! A vector holds the design's inputs just before the rise, and its
//! outputs then: the state the last rise left, with those inputs. The
//! wrapper gives the same: inputs written and the design waited for, the
//! outputs read, then one cycle stepped. As with `creda_wave`'s replay, an
//! input must not change in the same instant as the rise that takes it,
//! since a VCD keeps only an instant's last values.

use std::collections::HashMap;
use std::fmt;

use creda_core::{Bit, Value};
use creda_wave::vcd::{Vcd, Writer};
use serde_json::{Value as Json, json};

use crate::drive::{Access, Bus, Device, Place};
use crate::{REG_STATUS, REG_STEP};

/// One cycle: the time of the rise, the inputs and outputs before it, in
/// the map's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Cycle {
    pub time: u64,
    pub inputs: Vec<Value>,
    pub outputs: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vectors {
    pub timescale: String,
    pub scope: String,
    pub clock: String,
    pub inputs: Vec<Place>,
    pub outputs: Vec<Place>,
    pub cycles: Vec<Cycle>,
}

fn places(map: &Json, key: &str) -> Result<Vec<Place>, String> {
    map[key]
        .as_array()
        .ok_or_else(|| format!("the map has no `{key}`"))?
        .iter()
        .map(|port| {
            Ok(Place {
                name: port["name"]
                    .as_str()
                    .ok_or("a port of the map has no name")?
                    .to_owned(),
                width: port["width"]
                    .as_u64()
                    .ok_or("a port of the map has no width")? as u32,
                offset: port["offset"]
                    .as_u64()
                    .ok_or("a port of the map has no offset")? as u32,
            })
        })
        .collect()
}

/// The vectors of a run: `scope` the design's place in the VCD (`tb.dut`
/// for a testbench's, the top's name for the page's), the top's name if
/// not given. At most `most` cycles, if given.
pub fn vectors(
    vcd: &Vcd,
    map: &Json,
    scope: Option<&str>,
    most: Option<usize>,
) -> Result<Vectors, String> {
    let top = map["top"].as_str().unwrap_or("");
    let scope = scope.unwrap_or(top).to_owned();
    let inputs = places(map, "inputs")?;
    let outputs = places(map, "outputs")?;
    let clocks: Vec<&str> = map["clocks"]
        .as_array()
        .map(|clocks| clocks.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let code = |name: &str| {
        vcd.code(&format!("{scope}.{name}")).ok_or_else(|| {
            format!("the run has no `{scope}.{name}`: is `{scope}` where the design is in it?")
        })
    };
    let clock = match clocks.as_slice() {
        [] => {
            return Err(format!(
                "`{top}` has no clock: there are no cycles to compare"
            ));
        }
        [one] => (*one).to_owned(),
        [first, rest @ ..] => {
            // One clock drives all of them on the FPGA: so they must be
            // one in the run.
            let first_code = code(first)?;
            for other in rest {
                if code(other)? != first_code && rises(vcd, code(other)?) != rises(vcd, first_code)
                {
                    return Err(format!(
                        "`{top}` has clocks that do not rise together (`{first}`, `{other}`): the FPGA gives all one clock"
                    ));
                }
            }
            (*first).to_owned()
        }
    };
    let clock_code = code(&clock)?;
    let input_codes: Vec<u32> = inputs
        .iter()
        .map(|place| code(&place.name))
        .collect::<Result<_, _>>()?;
    let output_codes: Vec<u32> = outputs
        .iter()
        .map(|place| code(&place.name))
        .collect::<Result<_, _>>()?;

    let mut now: Vec<Value> = vcd
        .widths
        .iter()
        .map(|width| Value::from_bits(std::iter::repeat_n(Bit::X, *width as usize)))
        .collect();
    let mut cycles = Vec::new();
    let mut at = 0;
    while at < vcd.changes.len() {
        let time = vcd.changes[at].time;
        let end = vcd.changes[at..]
            .iter()
            .position(|change| change.time != time)
            .map_or(vcd.changes.len(), |n| at + n);
        let rises = vcd.changes[at..end]
            .iter()
            .any(|change| change.code == clock_code && change.value.bit(0) == Bit::One)
            && now[clock_code as usize].bit(0) == Bit::Zero;
        if rises {
            cycles.push(Cycle {
                time,
                inputs: input_codes
                    .iter()
                    .map(|code| now[*code as usize].clone())
                    .collect(),
                outputs: output_codes
                    .iter()
                    .map(|code| now[*code as usize].clone())
                    .collect(),
            });
            if most.is_some_and(|most| cycles.len() >= most) {
                break;
            }
        }
        for change in &vcd.changes[at..end] {
            now[change.code as usize] = change.value.clone();
        }
        at = end;
    }
    if cycles.is_empty() {
        return Err(format!("`{scope}.{clock}` never rises in the run"));
    }
    Ok(Vectors {
        timescale: vcd.timescale.clone(),
        scope,
        clock,
        inputs,
        outputs,
        cycles,
    })
}

/// The times a code goes from 0 to 1.
fn rises(vcd: &Vcd, code: u32) -> Vec<u64> {
    let mut last = Bit::X;
    let mut times = Vec::new();
    for change in vcd.changes.iter().filter(|change| change.code == code) {
        let bit = change.value.bit(0);
        if bit == Bit::One && last == Bit::Zero {
            times.push(change.time);
        }
        last = bit;
    }
    times
}

/// A value as words, lowest first; a bit not known, 0.
pub fn words_of_value(value: &Value) -> Vec<u32> {
    let mut words = vec![0u32; value.width().div_ceil(32).max(1) as usize];
    for (at, bit) in value.bits().enumerate() {
        if bit == Bit::One {
            words[at / 32] |= 1 << (at % 32);
        }
    }
    words
}

/// The vectors' cycles on the device, `chunk` cycles to a batch: each
/// cycle's inputs written (those that changed), the design waited for,
/// its outputs read, one cycle stepped. What was read, for each cycle.
pub fn replay<B: Bus>(
    device: &mut Device<B>,
    vectors: &Vectors,
    chunk: usize,
    progress: &mut dyn FnMut(usize),
) -> Result<Vec<Vec<Vec<u32>>>, String> {
    if device.inputs != vectors.inputs || device.outputs != vectors.outputs {
        return Err(format!(
            "the design on the FPGA is not the one of the run: its ports differ (`{}`)",
            device.top
        ));
    }
    let ready = Access::Wait {
        address: REG_STATUS,
        mask: 1,
        value: 0,
    };
    let mut readings = Vec::with_capacity(vectors.cycles.len());
    let mut last: Vec<Option<Vec<u32>>> = vec![None; vectors.inputs.len()];
    for cycles in vectors.cycles.chunks(chunk.max(1)) {
        let mut accesses = Vec::new();
        let mut reads = Vec::new();
        for cycle in cycles {
            for ((place, value), last) in vectors
                .inputs
                .iter()
                .zip(&cycle.inputs)
                .zip(last.iter_mut())
            {
                let words = words_of_value(value);
                if last.as_ref() != Some(&words) {
                    for (at, word) in words.iter().enumerate() {
                        accesses.push(Access::Write(place.offset + 4 * at as u32, *word));
                    }
                    *last = Some(words);
                }
            }
            accesses.push(ready);
            reads.push(accesses.len());
            for place in &vectors.outputs {
                for at in 0..place.words() {
                    accesses.push(Access::Read(place.offset + 4 * at));
                }
            }
            accesses.push(Access::Write(REG_STEP, 1));
            accesses.push(ready);
        }
        let answers = device.bus.batch(&accesses)?;
        for first in reads {
            let mut at = first;
            let mut cycle = Vec::new();
            for place in &vectors.outputs {
                let words = place.words() as usize;
                let mut value = answers[at..at + words].to_vec();
                at += words;
                let spare = place.words() * 32 - place.width;
                if let Some(top) = value.last_mut() {
                    *top &= u32::MAX >> spare;
                }
                cycle.push(value);
            }
            readings.push(cycle);
        }
        progress(readings.len());
    }
    Ok(readings)
}

/// An output that differs in a cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub cycle: usize,
    pub time: u64,
    pub output: String,
    pub simulation: Value,
    pub fpga: Value,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cycle {} (time {}): `{}` is {} in the simulation, {} on the FPGA",
            self.cycle, self.time, self.output, self.simulation, self.fpga
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub cycles: usize,
    /// Bits the simulation knew, compared.
    pub bits: u64,
    /// Cycles with a difference.
    pub differing: usize,
    /// The first differences, up to 20, in order.
    pub first: Vec<Difference>,
}

impl Comparison {
    pub fn same(&self) -> bool {
        self.differing == 0
    }
}

/// Words as a value of `width` bits.
pub fn value_of_words(width: u32, words: &[u32]) -> Value {
    Value::from_bits((0..width).map(|at| {
        if words
            .get((at / 32) as usize)
            .is_some_and(|word| word >> (at % 32) & 1 == 1)
        {
            Bit::One
        } else {
            Bit::Zero
        }
    }))
}

pub fn compare(vectors: &Vectors, readings: &[Vec<Vec<u32>>]) -> Comparison {
    let mut comparison = Comparison {
        cycles: readings.len().min(vectors.cycles.len()),
        bits: 0,
        differing: 0,
        first: Vec::new(),
    };
    for (index, (cycle, read)) in vectors.cycles.iter().zip(readings).enumerate() {
        let mut differs = false;
        for ((place, simulation), words) in vectors.outputs.iter().zip(&cycle.outputs).zip(read) {
            let fpga = value_of_words(place.width, words);
            let mut same = true;
            for (ours, theirs) in simulation.bits().zip(fpga.bits()) {
                if ours.is_known() {
                    comparison.bits += 1;
                    same &= ours == theirs;
                }
            }
            if !same {
                differs = true;
                if comparison.first.len() < 20 {
                    comparison.first.push(Difference {
                        cycle: index,
                        time: cycle.time,
                        output: place.name.clone(),
                        simulation: simulation.clone(),
                        fpga,
                    });
                }
            }
        }
        comparison.differing += usize::from(differs);
    }
    comparison
}

/// The two runs as one VCD: `simulation` the inputs and outputs before
/// each rise, `fpga` the outputs read, each at the rise's time.
pub fn both_vcd(vectors: &Vectors, readings: &[Vec<Vec<u32>>]) -> Result<String, String> {
    let mut vars: Vec<(String, u32)> = vec![(format!("simulation.{}", vectors.clock), 1)];
    vars.extend(
        vectors
            .inputs
            .iter()
            .map(|place| (format!("simulation.{}", place.name), place.width)),
    );
    vars.extend(
        vectors
            .outputs
            .iter()
            .map(|place| (format!("simulation.{}", place.name), place.width)),
    );
    vars.extend(
        vectors
            .outputs
            .iter()
            .map(|place| (format!("fpga.{}", place.name), place.width)),
    );
    let named: Vec<(&str, u32)> = vars
        .iter()
        .map(|(name, width)| (name.as_str(), *width))
        .collect();
    let mut writer =
        Writer::new(Vec::new(), &vectors.timescale, &named).map_err(|error| error.to_string())?;
    let (ins, outs) = (vectors.inputs.len(), vectors.outputs.len());
    let mut last: HashMap<usize, Value> = HashMap::new();
    let mut put = |writer: &mut Writer<Vec<u8>>,
                   time: u64,
                   index: usize,
                   value: Value|
     -> Result<(), String> {
        if last.get(&index) != Some(&value) {
            writer
                .change(time, index, &value)
                .map_err(|error| error.to_string())?;
            last.insert(index, value);
        }
        Ok(())
    };
    for (cycle, read) in vectors.cycles.iter().zip(readings) {
        // Just before the rise: the vector; at it, the clock up.
        let before = cycle.time.saturating_sub(1);
        put(&mut writer, before, 0, Value::from_u64(1, 0))?;
        for (at, value) in cycle.inputs.iter().enumerate() {
            put(&mut writer, before, 1 + at, value.clone())?;
        }
        for (at, value) in cycle.outputs.iter().enumerate() {
            put(&mut writer, before, 1 + ins + at, value.clone())?;
        }
        for (at, (place, words)) in vectors.outputs.iter().zip(read).enumerate() {
            put(
                &mut writer,
                before,
                1 + ins + outs + at,
                value_of_words(place.width, words),
            )?;
        }
        put(&mut writer, cycle.time, 0, Value::from_u64(1, 1))?;
    }
    let bytes = writer.finish().map_err(|error| error.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Vectors as JSON for the agent: each cycle's inputs, as hex, in the
/// map's order.
pub fn cycles_json(vectors: &Vectors) -> Json {
    json!({
        "inputs": vectors.inputs.iter().map(|place| &place.name).collect::<Vec<_>>(),
        "cycles": vectors.cycles.iter().map(|cycle| cycle.inputs.iter().map(|value| crate::drive::hex_of(&words_of_value(value))).collect::<Vec<_>>()).collect::<Vec<_>>(),
    })
}

/// A comparison as JSON, for the page.
pub fn comparison_json(comparison: &Comparison) -> Json {
    json!({
        "cycles": comparison.cycles,
        "bits": comparison.bits,
        "differing": comparison.differing,
        "same": comparison.same(),
        "first": comparison.first.iter().map(|difference| json!({
            "cycle": difference.cycle, "time": difference.time, "output": difference.output,
            "simulation": difference.simulation.to_string(), "fpga": difference.fpga.to_string(),
        })).collect::<Vec<_>>(),
    })
}

/// Vectors of inputs alone, as the agent is sent them: the outputs are
/// what the FPGA gives.
pub fn inputs_only(inputs: &[Place], outputs: &[Place], body: &Json) -> Result<Vectors, String> {
    let names: Vec<&str> = body["inputs"]
        .as_array()
        .ok_or("a replay wants `inputs`: the names, in order")?
        .iter()
        .filter_map(Json::as_str)
        .collect();
    let wanted: Vec<&str> = inputs.iter().map(|place| place.name.as_str()).collect();
    if names != wanted {
        return Err(format!(
            "the inputs sent ({}) are not the design's ({})",
            names.join(", "),
            wanted.join(", ")
        ));
    }
    let cycles = body["cycles"]
        .as_array()
        .ok_or("a replay wants `cycles`: each the inputs' values")?;
    let cycles = cycles
        .iter()
        .enumerate()
        .map(|(at, cycle)| {
            let values = cycle
                .as_array()
                .filter(|values| values.len() == inputs.len())
                .ok_or_else(|| format!("cycle {at} has not a value for each input"))?;
            let inputs = values
                .iter()
                .zip(inputs)
                .map(|(value, place)| {
                    let text = value
                        .as_str()
                        .ok_or_else(|| format!("cycle {at}: a value is not text"))?;
                    Ok(value_of_words(
                        place.width,
                        &crate::drive::words_of(place.width, text)
                            .map_err(|why| format!("cycle {at}: `{}`: {why}", place.name))?,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Cycle {
                time: at as u64,
                inputs,
                outputs: Vec::new(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Vectors {
        timescale: "1ns".to_owned(),
        scope: String::new(),
        clock: String::new(),
        inputs: inputs.to_vec(),
        outputs: outputs.to_vec(),
        cycles,
    })
}

/// What was read, as JSON: for each cycle, the outputs as hex.
pub fn readings_json(outputs: &[Place], readings: &[Vec<Vec<u32>>]) -> Json {
    json!({
        "outputs": outputs.iter().map(|place| &place.name).collect::<Vec<_>>(),
        "cycles": readings.iter().map(|cycle| cycle.iter().map(|words| crate::drive::hex_of(words)).collect::<Vec<_>>()).collect::<Vec<_>>(),
    })
}

/// Readings from their JSON.
pub fn readings_of(outputs: &[Place], body: &Json) -> Result<Vec<Vec<Vec<u32>>>, String> {
    let cycles = body["cycles"]
        .as_array()
        .ok_or("the readings have no `cycles`")?;
    cycles
        .iter()
        .map(|cycle| {
            let values = cycle
                .as_array()
                .filter(|values| values.len() == outputs.len())
                .ok_or("a cycle has not a value for each output")?;
            values
                .iter()
                .zip(outputs)
                .map(|(value, place)| {
                    crate::drive::words_of(place.width, value.as_str().unwrap_or(""))
                })
                .collect()
        })
        .collect()
}
