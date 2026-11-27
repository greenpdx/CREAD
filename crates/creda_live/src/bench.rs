//! The stimulus of a run, as a file: what was done to each input, and
//! when.
//!
//! ```ron
//! Bench(
//!   power_up: X,
//!   until: 2610,
//!   steps: [
//!     Step(at: 0, input: "clk", clock: 10),
//!     Step(at: 0, input: "rst", value: "1"),
//!     Step(at: 20, input: "rst", value: "0"),
//!   ],
//! )
//! ```
//!
//! One step to a line, in the order they were made, so that a run
//! carried further only adds lines.

use creda_core::value::Value;
use creda_sim::PowerUp;
use ron::extensions::Extensions;
use serde::Deserialize;

/// What a step does to its input.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum What {
    /// Gives it a value, which it keeps until the next step.
    Value(Value),
    /// Makes it a clock of this period, low now and rising half a
    /// period on.
    Clock(u64),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    pub at: u64,
    pub input: String,
    pub what: What,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Bench {
    pub power_up: PowerUp,
    /// The time the run was taken to.
    pub until: u64,
    pub steps: Vec<Step>,
}

/// A value from text: a number, as `12`, `0x1f` or `0b0101`, or bits
/// that may be unknown, as `0b1x0z` or `x`. A lone `x` or `z` fills the
/// width. A number must fit the width.
pub fn parse_value(text: &str, width: u32) -> Result<Value, String> {
    let text = text.trim().replace('_', "");
    let lower = text.to_ascii_lowercase();
    let too_wide = || format!("`{text}` does not fit in {width} bits");
    if lower == "x" || lower == "z" {
        let bit = lower.repeat(width as usize);
        return Value::from_binary_str(&bit).ok_or_else(too_wide);
    }
    if let Some(bits) = lower.strip_prefix("0b") {
        if bits.is_empty() || bits.len() > width as usize {
            return Err(too_wide());
        }
        let padded = format!("{bits:0>width$}", width = width as usize);
        return Value::from_binary_str(&padded)
            .ok_or_else(|| format!("`{text}` is not binary: 0, 1, x and z"));
    }
    let not_a_value = || format!("`{text}` is not a value: a number, 0x hex, 0b binary, x or z");
    if let Some(hex) = lower.strip_prefix("0x") {
        // Hex may be as wide as the input is: four bits to a digit.
        let digits: Option<Vec<u32>> = hex.chars().map(|digit| digit.to_digit(16)).collect();
        let digits = digits.filter(|digits| !digits.is_empty());
        let bits: String = digits
            .ok_or_else(not_a_value)?
            .iter()
            .map(|digit| format!("{digit:04b}"))
            .collect();
        let bits = bits.trim_start_matches('0');
        if bits.len() > width as usize {
            return Err(too_wide());
        }
        let padded = format!("{bits:0>width$}", width = width as usize);
        return Value::from_binary_str(&padded).ok_or_else(not_a_value);
    }
    let number: u64 = lower.parse().map_err(|_| not_a_value())?;
    if width < 64 && number >> width != 0 {
        return Err(too_wide());
    }
    Ok(Value::from_u64(width, number))
}

/// A value as text that [`parse_value`] reads back the same: a decimal
/// number if every bit is known and it fits in 64 bits, or else binary.
pub fn write_value(value: &Value) -> String {
    match value.to_u64() {
        Some(number) if value.width() <= 64 => number.to_string(),
        _ => format!("0b{value}"),
    }
}

#[derive(Deserialize)]
#[serde(rename = "PowerUp")]
enum PowerUpFile {
    X,
    Zero,
}

#[derive(Deserialize)]
#[serde(rename = "Step", deny_unknown_fields)]
struct StepFile {
    at: u64,
    input: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    clock: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename = "Bench", deny_unknown_fields)]
struct BenchFile {
    power_up: PowerUpFile,
    until: u64,
    #[serde(default)]
    steps: Vec<StepFile>,
}

/// A step as it is in a file, its value still text: how wide the input
/// is, only the project can say.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unsized {
    pub power_up: PowerUp,
    pub until: u64,
    /// For each step: when, which input, and a value as text or a
    /// clock's period.
    pub steps: Vec<(u64, String, Result<String, u64>)>,
}

/// Reads a bench file. The error, if any, starts with the line and
/// column.
pub fn read(text: &str) -> Result<Unsized, String> {
    // A step has a value or a clock, written plainly and not as `Some`.
    let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    let file: BenchFile = options.from_str(text).map_err(|error| error.to_string())?;
    let mut steps = Vec::with_capacity(file.steps.len());
    let mut last = 0;
    for step in file.steps {
        if step.at < last {
            return Err(format!(
                "the step for `{}` at {} comes after one at {last}; steps are in order of time",
                step.input, step.at
            ));
        }
        last = step.at;
        let what = match (step.value, step.clock) {
            (Some(value), None) => Ok(value),
            (None, Some(period)) => Err(period),
            _ => {
                return Err(format!(
                    "the step for `{}` at {} must have a `value` or a `clock`, and not both",
                    step.input, step.at
                ));
            }
        };
        steps.push((step.at, step.input, what));
    }
    if file.until < last {
        return Err(format!(
            "the run ends at {}, before its last step at {last}",
            file.until
        ));
    }
    Ok(Unsized {
        power_up: match file.power_up {
            PowerUpFile::X => PowerUp::X,
            PowerUpFile::Zero => PowerUp::Zero,
        },
        until: file.until,
        steps,
    })
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Writes a bench as the text of its file.
pub fn write(bench: &Bench) -> String {
    let power_up = match bench.power_up {
        PowerUp::X => "X",
        PowerUp::Zero => "Zero",
    };
    let mut out = format!(
        "Bench(\n  power_up: {power_up},\n  until: {},\n  steps: [\n",
        bench.until
    );
    for step in &bench.steps {
        let what = match &step.what {
            What::Value(value) => format!("value: {}", quoted(&write_value(value))),
            What::Clock(period) => format!("clock: {period}"),
        };
        out.push_str(&format!(
            "    Step(at: {}, input: {}, {what}),\n",
            step.at,
            quoted(&step.input)
        ));
    }
    out.push_str("  ],\n)\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(text: &str) -> Value {
        Value::from_binary_str(text).unwrap()
    }

    #[test]
    fn values_are_read_from_text() {
        assert_eq!(parse_value("12", 8), Ok(Value::from_u64(8, 12)));
        assert_eq!(parse_value(" 0x1F ", 8), Ok(Value::from_u64(8, 31)));
        // Hex is not held to 64 bits, and leading zeros do not count.
        let wide = parse_value("0x1_0000_0000_0000_0005", 68).unwrap();
        assert_eq!(wide.to_string(), format!("0001{}0101", "0".repeat(60)));
        assert_eq!(parse_value("0x0001f", 5), Ok(Value::from_u64(5, 31)));
        assert_eq!(
            parse_value("0x20", 5),
            Err("`0x20` does not fit in 5 bits".into())
        );
        assert!(parse_value("0x", 8).is_err());
        assert!(parse_value("0xg", 8).is_err());
        assert_eq!(parse_value("0b101", 8), Ok(Value::from_u64(8, 5)));
        assert_eq!(parse_value("0b1x0z", 4), Ok(bits("1x0z")));
        assert_eq!(parse_value("0b1x", 4), Ok(bits("001x")));
        assert_eq!(parse_value("x", 3), Ok(bits("xxx")));
        assert_eq!(parse_value("Z", 2), Ok(bits("zz")));
        assert_eq!(parse_value("1_000", 16), Ok(Value::from_u64(16, 1000)));
        assert_eq!(parse_value("255", 8), Ok(Value::from_u64(8, 255)));
        assert_eq!(
            parse_value("18446744073709551615", 64),
            Ok(Value::from_u64(64, u64::MAX))
        );
        for (text, width, reason) in [
            ("256", 8, "`256` does not fit in 8 bits"),
            ("0b10101", 4, "`0b10101` does not fit in 4 bits"),
            ("0b", 4, "`0b` does not fit in 4 bits"),
            ("0b12", 4, "`0b12` is not binary: 0, 1, x and z"),
            (
                "ten",
                8,
                "`ten` is not a value: a number, 0x hex, 0b binary, x or z",
            ),
            (
                "-1",
                8,
                "`-1` is not a value: a number, 0x hex, 0b binary, x or z",
            ),
        ] {
            assert_eq!(parse_value(text, width), Err(reason.to_owned()));
        }
    }

    #[test]
    fn a_value_written_reads_back() {
        for value in [
            Value::from_u64(1, 1),
            Value::from_u64(8, 200),
            Value::from_u64(64, u64::MAX),
            bits("1x0z"),
            bits("zzzz"),
            Value::from_planes(70, vec![5, 1], vec![0, 0]),
        ] {
            let text = write_value(&value);
            assert_eq!(parse_value(&text, value.width()), Ok(value), "{text}");
        }
    }

    #[test]
    fn a_bench_is_written_and_read() {
        let bench = Bench {
            power_up: PowerUp::Zero,
            until: 40,
            steps: vec![
                Step {
                    at: 0,
                    input: "clk".into(),
                    what: What::Clock(10),
                },
                Step {
                    at: 0,
                    input: "d".into(),
                    what: What::Value(bits("1x")),
                },
                Step {
                    at: 20,
                    input: "odd \"name\"".into(),
                    what: What::Value(Value::from_u64(8, 7)),
                },
            ],
        };
        let text = write(&bench);
        assert_eq!(
            text,
            "Bench(\n  power_up: Zero,\n  until: 40,\n  steps: [\n    Step(at: 0, input: \"clk\", clock: 10),\n    Step(at: 0, input: \"d\", value: \"0b1x\"),\n    Step(at: 20, input: \"odd \\\"name\\\"\", value: \"7\"),\n  ],\n)\n"
        );
        let read = read(&text).unwrap();
        assert_eq!((read.power_up, read.until), (PowerUp::Zero, 40));
        assert_eq!(
            read.steps,
            [
                (0, "clk".to_owned(), Err(10)),
                (0, "d".to_owned(), Ok("0b1x".to_owned())),
                (20, "odd \"name\"".to_owned(), Ok("7".to_owned())),
            ]
        );
    }

    #[test]
    fn a_bench_that_makes_no_sense_is_refused() {
        let wrong = |steps: &str, until: u64| {
            read(&format!(
                "Bench(power_up: X, until: {until}, steps: [{steps}])"
            ))
            .unwrap_err()
        };
        assert_eq!(
            wrong(
                r#"Step(at: 5, input: "a", value: "1"), Step(at: 3, input: "b", value: "1")"#,
                9
            ),
            "the step for `b` at 3 comes after one at 5; steps are in order of time"
        );
        assert_eq!(
            wrong(r#"Step(at: 5, input: "a")"#, 9),
            "the step for `a` at 5 must have a `value` or a `clock`, and not both"
        );
        assert_eq!(
            wrong(r#"Step(at: 5, input: "a", value: "1", clock: 2)"#, 9),
            "the step for `a` at 5 must have a `value` or a `clock`, and not both"
        );
        assert_eq!(
            wrong(r#"Step(at: 5, input: "a", value: "1")"#, 4),
            "the run ends at 4, before its last step at 5"
        );
        assert!(
            read("Bench(power_up: Maybe, until: 1)")
                .unwrap_err()
                .contains("Maybe")
        );
        assert!(read("Bench(").unwrap_err().starts_with("1:"));
    }
}
