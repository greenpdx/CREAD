//! A project being simulated: what the worker holds.
//!
//! The page sends the project's files and gets back what every port and
//! net of the top module carries. It sets an input and gets the values
//! again. Everything about simulating is in `creda_live`; this is its
//! face to JavaScript.

use creda_live::Session;
use creda_live::bench::write_value;
use creda_live::session::Drive;
use creda_schem::draw::written;
use creda_sim::PowerUp;
use serde_json::{Value as Json, json};
use wasm_bindgen::prelude::*;

use crate::project::read_files;

#[wasm_bindgen]
pub struct Live {
    session: Session,
}

impl Live {
    /// Starts simulating a project's top module from its files. Every
    /// input in `keep`, a name and a value as text, is given that value
    /// if the module still has such an input and the value still fits.
    pub fn open(
        files: &[(String, String)],
        zero: bool,
        keep: &[(String, String)],
    ) -> Result<Live, String> {
        let (project, ..) = read_files(files)?;
        let power_up = if zero { PowerUp::Zero } else { PowerUp::X };
        let mut session = Session::new(&project, power_up)?;
        for (name, text) in keep {
            // An input that has gone, or changed its width, starts at
            // zero like any other.
            let _ = session.set_text(name, text);
        }
        Ok(Live { session })
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Gives an input a value, from text. Where no input is a clock,
    /// time then moves on one unit, so that each change made by hand is
    /// an instant of its own in the history.
    pub fn set(&mut self, input: &str, text: &str) -> Result<(), String> {
        self.session.set_text(input, text)?;
        if self.session.next_edge().is_none() {
            self.session.wait(1)?;
        }
        Ok(())
    }

    /// The state for the page: the time, what every port and net of the
    /// top module carries by its ID, and the inputs and outputs by name
    /// with their values as they are to be shown.
    pub fn state_json(&self) -> Json {
        let session = &self.session;
        let values = session.values();
        let bits: serde_json::Map<String, Json> = session
            .signals()
            .iter()
            .zip(&values)
            .map(|(signal, value)| (signal.id.clone(), Json::from(value.to_string())))
            .collect();
        let value_of = |id: &str| {
            let number = session.signals().iter().position(|signal| signal.id == id);
            number.map(|number| &values[number])
        };
        let inputs: Vec<Json> = session
            .inputs()
            .iter()
            .map(|input| {
                let value = value_of(&input.id);
                json!({
                    "id": input.id,
                    "name": input.name,
                    "width": input.width,
                    "bits": value.map(ToString::to_string),
                    // As it can be typed back.
                    "text": value.map(write_value),
                    "clock": match input.drive {
                        Drive::Clock { period, .. } => Some(period),
                        Drive::Value(_) => None,
                    },
                })
            })
            .collect();
        // The ports that are not inputs, in the order of the drawing:
        // signals are ports first, then nets, whose IDs begin with `n`.
        let outputs: Vec<Json> = session
            .signals()
            .iter()
            .zip(&values)
            .filter(|(signal, _)| {
                signal.id.starts_with("p_")
                    && !session.inputs().iter().any(|input| input.id == signal.id)
            })
            .map(|(signal, value)| {
                json!({
                    "id": signal.id,
                    "name": signal.name,
                    "width": signal.width,
                    "bits": value.to_string(),
                    "text": written(&value.to_string()),
                })
            })
            .collect();
        json!({
            "time": session.time(),
            "values": bits,
            "inputs": inputs,
            "outputs": outputs,
        })
    }
}

#[wasm_bindgen]
impl Live {
    /// Starts simulating: the files as paths and texts in the same
    /// order, whether registers power up as zero and not X, and inputs
    /// to give values from the start, as names and texts in the same
    /// order.
    #[wasm_bindgen(constructor)]
    pub fn new(
        paths: Vec<String>,
        texts: Vec<String>,
        zero: bool,
        keep_names: Vec<String>,
        keep_texts: Vec<String>,
    ) -> Result<Live, JsError> {
        let files: Vec<(String, String)> = paths.into_iter().zip(texts).collect();
        let keep: Vec<(String, String)> = keep_names.into_iter().zip(keep_texts).collect();
        Live::open(&files, zero, &keep).map_err(|error| JsError::new(&error))
    }

    /// Gives an input a value, from text such as `12`, `0x1f`, `0b1x`
    /// or `x`.
    pub fn set_input(&mut self, input: &str, text: &str) -> Result<(), JsError> {
        self.set(input, text).map_err(|error| JsError::new(&error))
    }

    /// The state for the page, as JSON.
    pub fn state(&self) -> String {
        self.state_json().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(name: &str) -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/projects")
            .join(name);
        let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap();
        vec![
            ("creda.toml".to_owned(), read(dir.join("creda.toml"))),
            (
                format!("modules/{name}.ron"),
                read(dir.join(format!("modules/{name}.ron"))),
            ),
        ]
    }

    #[test]
    fn the_alu_answers_at_once_with_no_clock() {
        let mut live = Live::open(&files("mini_alu"), false, &[]).unwrap();
        let state = live.state_json();
        assert_eq!(state["time"], 0);
        let names = |list: &Json| -> Vec<String> {
            let list = list.as_array().unwrap().iter();
            list.map(|each| each["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&state["inputs"]), ["a", "b", "op"]);
        assert_eq!(names(&state["outputs"]), ["y", "zero"]);
        // Inputs start at zero: 0 + 0 is 0, and that is zero.
        let shown = |state: &Json| -> Vec<String> {
            let list = state["outputs"].as_array().unwrap().iter();
            list.map(|each| each["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(shown(&state), ["00", "1"]);

        // 3 + 5, 3 - 5, 3 & 5, 3 ^ 5, each as soon as it is set.
        live.set("a", "3").unwrap();
        live.set("b", "0x5").unwrap();
        let mut seen = Vec::new();
        for op in 0..4 {
            live.set("op", &op.to_string()).unwrap();
            seen.push(shown(&live.state_json()).join(" "));
        }
        assert_eq!(seen, ["08 0", "fe 0", "01 0", "06 0"]);
        live.set("b", "3").unwrap();
        assert_eq!(shown(&live.state_json()), ["00", "1"], "3 ^ 3");
        // With no clock, each change by hand moved time on one unit.
        let state = live.state_json();
        assert_eq!(state["time"], 7);
        assert_eq!(live.session().history().end(), 7);
        // What an input is, as bits and as it can be typed back.
        assert_eq!(
            state["inputs"][0],
            json!({"id": state["inputs"][0]["id"], "name": "a", "width": 8, "bits": "00000011", "text": "3", "clock": null})
        );
        // Every port and net is in the values, by ID.
        let values = state["values"].as_object().unwrap();
        assert_eq!(values.len(), 5 + 9);
        assert_eq!(
            values[state["inputs"][0]["id"].as_str().unwrap()],
            "00000011"
        );

        // Unknown bits go through as they should: X and anything is X,
        // but X & 0 is 0.
        live.set("a", "x").unwrap();
        assert_eq!(shown(&live.state_json()), ["xx", "x"]);
        live.set("op", "2").unwrap();
        live.set("b", "0").unwrap();
        assert_eq!(shown(&live.state_json()), ["00", "1"]);

        // What cannot be set says why, and changes nothing.
        let before = live.state_json();
        assert_eq!(
            live.set("a", "256").unwrap_err(),
            "`256` does not fit in 8 bits"
        );
        assert_eq!(
            live.set("y", "1").unwrap_err(),
            "the top module has no input `y`"
        );
        assert_eq!(live.state_json(), before);
    }

    #[test]
    fn inputs_are_kept_when_a_session_is_opened_again() {
        let keep = [
            ("en".to_owned(), "1".to_owned()),
            ("gone".to_owned(), "1".to_owned()),
            ("rst".to_owned(), "300".to_owned()),
        ];
        let live = Live::open(&files("counter"), true, &keep).unwrap();
        let state = live.state_json();
        let bits: Vec<&str> = state["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|input| input["bits"].as_str().unwrap())
            .collect();
        assert_eq!(bits, ["0", "0", "1"], "clk, rst, en");
        assert_eq!(state["time"], 0);
        // Powered up as zero, the count is known before any clock.
        assert_eq!(state["outputs"][0]["text"], "00");
        let unknown = Live::open(&files("counter"), false, &[]).unwrap();
        assert_eq!(unknown.state_json()["outputs"][0]["text"], "xx");

        assert_eq!(
            Live::open(&[], false, &[]).err().unwrap(),
            "there is no `creda.toml`, so this is not a project"
        );
    }
}
