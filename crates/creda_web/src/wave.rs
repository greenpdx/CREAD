//! The waveform on the page: the view, and the canvas it is drawn on.
//!
//! The history is in the worker. The page asks this what it needs,
//! passes that to the worker, and gives the answer back here to draw.

use creda_live::wave::{Act, Wave as View, What, Window, shown};
use creda_schem::editor::{RADIXES, radix_name};
use creda_schem::model::Radix;
use serde_json::{Value as Json, json};
use wasm_bindgen::prelude::*;

use crate::canvas;

#[wasm_bindgen]
pub struct Wave {
    view: View,
    size: (f64, f64),
}

impl Wave {
    pub fn start(width: f64, height: f64) -> Wave {
        Wave {
            view: View::new(width, height),
            size: (width, height),
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Sets the rows from JSON: for each probe its ID, the ID of the
    /// port or net it is on, the name of that, and its radix by name.
    pub fn probes_from(&mut self, probes: &str) -> Result<(), String> {
        let list: Vec<Json> = serde_json::from_str(probes).map_err(|error| error.to_string())?;
        let text = |entry: &Json, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
        let rows = list
            .iter()
            .map(|entry| {
                let name = text(entry, "radix");
                let radix = RADIXES.iter().find(|(each, _)| *each == name);
                let radix = radix.and_then(|(_, radix)| *radix).unwrap_or(Radix::Hex);
                // For the state of a machine, each state's code and name.
                let names = entry["names"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|pair| Some((pair[0].as_u64()?, pair[1].as_str()?.to_owned())))
                    .collect();
                (
                    text(entry, "probe"),
                    text(entry, "of"),
                    text(entry, "name"),
                    radix,
                    names,
                )
            })
            .collect();
        self.view.set_named_probes(rows);
        Ok(())
    }

    pub fn window_from(&mut self, window: &str) -> Result<(), String> {
        let window: Window = serde_json::from_str(window).map_err(|error| error.to_string())?;
        self.view.set_window(window);
        Ok(())
    }

    /// A short account of the wave, for the page around the canvas.
    pub fn status_json(&self) -> Json {
        let (from, scale) = self.view.view();
        let values = self.view.at_cursor();
        let rows: Vec<Json> = self
            .view
            .rows()
            .iter()
            .zip(values)
            .map(|(row, value)| {
                json!({
                    "probe": row.probe,
                    "of": row.of,
                    "name": row.name,
                    "radix": radix_name(row.radix),
                    "open": row.open,
                    "value": value,
                })
            })
            .collect();
        json!({
            "from": from,
            "scale": scale,
            "cursor": self.view.cursor(),
            "end": self.view.end(),
            "marker": self.view.marker(),
            "selected": self.view.selected(),
            "scroll": self.view.scroll(),
            "rows": rows,
        })
    }
}

fn refused(result: Result<(), String>) -> Result<(), JsError> {
    result.map_err(|error| JsError::new(&error))
}

#[wasm_bindgen]
impl Wave {
    #[wasm_bindgen(constructor)]
    pub fn new(width: f64, height: f64) -> Wave {
        Wave::start(width, height)
    }

    /// Tells the wave the size of its canvas, in CSS pixels.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.size = (width, height);
        self.view.resize(width, height);
    }

    /// Sets the rows, from the JSON `Project::probes` gives.
    pub fn set_probes(&mut self, probes: &str) -> Result<(), JsError> {
        refused(self.probes_from(probes))
    }

    /// What to ask the worker for, as JSON.
    pub fn request(&self) -> String {
        serde_json::to_string(&self.view.request()).expect("a request is plain data")
    }

    /// The worker's answer, as JSON.
    pub fn set_window(&mut self, window: &str) -> Result<(), JsError> {
        refused(self.window_from(window))
    }

    pub fn pointer_down(&mut self, x: f64, y: f64, shift: bool) {
        self.view.pointer_down(x, y, shift);
    }

    pub fn pointer_move(&mut self, x: f64, y: f64) {
        self.view.pointer_move(x, y);
    }

    /// The button comes up. If a row was dragged to another place,
    /// returns which probe and to where, as JSON, for the page to do.
    pub fn pointer_up(&mut self, x: f64, y: f64) -> Option<String> {
        let Act::Move { probe, index } = self.view.pointer_up(x, y)?;
        Some(json!({"probe": probe, "index": index}).to_string())
    }

    /// Scrolls the rows by so many pixels, down the list for more.
    pub fn scroll_by(&mut self, dy: f64) {
        self.view.scroll_by(dy);
    }

    /// The next row whose name has these letters, after the one
    /// selected: selected and scrolled into view. Its probe, or none.
    pub fn find(&mut self, text: &str) -> Option<String> {
        let found = self.view.find(text)?.to_owned();
        self.view.show_row(&found);
        Some(found)
    }

    /// The time from the marker to the cursor, the whole of it, in view.
    /// False if there is not both.
    pub fn zoom_to_span(&mut self) -> bool {
        self.view.zoom_to_span()
    }

    /// Moves the times shown by a distance on the screen, in CSS pixels.
    /// Shows the times from `from` to `to` across the plot.
    pub fn show_span(&mut self, from: f64, to: f64) {
        self.view.show_span(from, to);
    }

    pub fn pan(&mut self, dx: f64) {
        self.view.pan(dx);
    }

    /// Zooms time about a point of the screen.
    pub fn wheel(&mut self, x: f64, factor: f64) {
        self.view.wheel(x, factor);
    }

    /// Shows the whole run, and keeps up with it.
    pub fn fit(&mut self) {
        self.view.fit();
    }

    /// Puts the cursor at a time, as a press there would.
    pub fn cursor_at(&mut self, time: f64) {
        self.view.set_cursor(Some(time.max(0.0) as u64));
    }

    /// Takes the cursor and the marker away: the sheet is live again.
    pub fn clear_cursor(&mut self) {
        self.view.set_cursor(None);
    }

    /// Selects the row of a probe, or none.
    pub fn select(&mut self, probe: Option<String>) {
        self.view.select(probe.as_deref());
    }

    /// A short account of the wave, as JSON: the time at the left edge
    /// and pixels to a time unit, the cursor and the marker, the probe
    /// selected, and each row with its value at the cursor.
    /// What is under a point of the plot, as JSON: the probe, what it is
    /// on, the time there and the top of its row; none off a row.
    pub fn place_at(&self, x: f64, y: f64) -> Option<String> {
        let (row, time, top) = self.view.place_at(x, y)?;
        let row = &self.view.rows()[row];
        Some(
            json!({"probe": row.probe, "of": row.of, "name": row.name, "time": time, "top": top})
                .to_string(),
        )
    }

    /// What the row under the pointer shows there, for the label that
    /// follows it, as JSON: the row's name (with the bit, for a bit of an
    /// open bus), the time, how many bits, and the value in hex; or that
    /// it changes more often than can be shown there. None off a row, and
    /// where the history does not reach.
    pub fn hover_at(&self, x: f64, y: f64) -> Option<String> {
        let hover = self.view.hover_at(x, y)?;
        let row = &self.view.rows()[hover.row];
        let name = match hover.bit {
            Some(bit) => format!("{}[{bit}]", row.name),
            None => row.name.clone(),
        };
        let (bits, hex) = match &hover.what {
            // Hex digits in upper case; x, z and X say what they say.
            What::Value(bits) => (
                bits.len(),
                Some(
                    shown(bits, Radix::Hex)
                        .chars()
                        .map(|c| {
                            if c.is_ascii_hexdigit() {
                                c.to_ascii_uppercase()
                            } else {
                                c
                            }
                        })
                        .collect::<String>(),
                ),
            ),
            What::Busy => (0, None),
            What::Nothing => return None,
        };
        Some(json!({"name": name, "time": hover.time, "bits": bits, "hex": hex}).to_string())
    }

    pub fn status(&self) -> String {
        self.status_json().to_string()
    }

    /// Paints the wave, and returns how many items it painted.
    pub fn draw(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        pixel_ratio: f64,
    ) -> Result<u32, JsValue> {
        let items = self.view.items();
        canvas::draw(context, &items, self.size, pixel_ratio)?;
        Ok(items.len() as u32)
    }
}

/// Bits as a radix by name writes them, for the page.
#[wasm_bindgen]
pub fn written_as(bits: &str, radix: &str) -> String {
    let found = RADIXES.iter().find(|(name, _)| *name == radix);
    shown(
        bits,
        found.and_then(|(_, radix)| *radix).unwrap_or(Radix::Hex),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::Live;

    fn counter() -> Vec<(String, String)> {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/counter");
        let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap();
        vec![
            ("creda.toml".to_owned(), read(dir.join("creda.toml"))),
            (
                "modules/counter.ron".to_owned(),
                read(dir.join("modules/counter.ron")),
            ),
        ]
    }

    #[test]
    fn the_page_and_the_worker_meet_in_json() {
        // The worker's side: the counter run for a while.
        let mut live = Live::open(&counter(), true, &[("en".to_owned(), "1".to_owned())]).unwrap();
        live.clock("clk", 10).unwrap();
        live.cycles(20).unwrap();

        // The page's side: two rows, as the project lists its probes.
        let mut wave = Wave::start(800.0, 160.0);
        wave.probes_from(
            r#"[{"probe": "b_q", "of": "p_q", "name": "q", "radix": "decimal"},
                {"probe": "b_c", "of": "p_clk", "name": "clk", "radix": "hex"}]"#,
        )
        .unwrap();
        let answer = live.window_json(&wave.request()).unwrap();
        wave.window_from(&answer).unwrap();
        // A press at a time puts the cursor there; the values at it come
        // with the next answer.
        let (from, scale) = wave.view().view();
        // At 94, the instant before the clock rises and the count goes on.
        let x = creda_live::wave::GUTTER + (94.0 - from) * scale;
        wave.pointer_down(x, 60.0, false);
        assert_eq!(wave.pointer_up(x, 60.0), None);
        let answer = live.window_json(&wave.request()).unwrap();
        wave.window_from(&answer).unwrap();
        let status = wave.status_json();
        assert_eq!(status["cursor"], 94);
        assert_eq!(
            status["rows"],
            json!([
                {"probe": "b_q", "of": "p_q", "name": "q", "radix": "decimal", "open": false, "value": "9"},
                {"probe": "b_c", "of": "p_clk", "name": "clk", "radix": "hex", "open": false, "value": "0"},
            ])
        );
        // A row dragged under the other is a move for the page to make.
        let row = |number: f64| creda_live::wave::AXIS + creda_live::wave::ROW * (number + 0.5);
        wave.pointer_down(40.0, row(0.0), false);
        assert_eq!(
            wave.pointer_up(40.0, row(1.0)).as_deref(),
            Some(r#"{"index":1,"probe":"b_q"}"#)
        );
        assert_eq!(wave.status_json()["selected"], "b_q");

        assert_eq!(written_as("11111110", "signed"), "-2");
        assert_eq!(written_as("11111110", "hex"), "fe");
        assert!(wave.window_from("{").is_err());
        assert!(live.window_json("{").is_err());
    }
}
