//! A schematic module on screen: what the page holds to show one.
//!
//! The page tells it the size of the canvas and what the pointer did,
//! and asks it to draw. Everything else is in `creda_schem`.

use creda_schem::draw::{Item, Scene, dump};
use creda_schem::file::read_module;
use creda_schem::geometry::disagreements;
use creda_schem::symbol::LibrarySymbols;
use creda_schem::view::View;
use wasm_bindgen::prelude::*;

use crate::canvas;

/// The counter of `tests/projects`, to have something to show before
/// the page can open files.
const SAMPLE: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

#[wasm_bindgen]
pub struct Sheet {
    scene: Scene,
    view: View,
}

impl Sheet {
    /// Opens a module from the text of its file, in a view of the given
    /// size that shows all of it.
    pub fn open(text: &str, width: f64, height: f64) -> Result<Sheet, String> {
        let module = read_module(text).map_err(|error| error.to_string())?;
        let symbols = LibrarySymbols;
        let problems = module
            .problems()
            .into_iter()
            .chain(disagreements(&module, &symbols));
        if let Some(problem) = { problems }.next() {
            return Err(problem);
        }
        let mut sheet = Sheet {
            scene: Scene::new(&module, &symbols),
            view: View::new(width, height),
        };
        sheet.fit();
        Ok(sheet)
    }

    /// The display list of what is on screen.
    pub fn items(&self) -> Vec<Item> {
        self.scene.draw(&self.view)
    }

    pub fn view(&self) -> &View {
        &self.view
    }
}

#[wasm_bindgen]
impl Sheet {
    /// Opens a module from the text of its `.ron` file.
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str, width: f64, height: f64) -> Result<Sheet, JsError> {
        Sheet::open(text, width, height).map_err(|error| JsError::new(&error))
    }

    /// The sample counter.
    pub fn sample(width: f64, height: f64) -> Sheet {
        Sheet::open(SAMPLE, width, height).expect("the sample is a sound module")
    }

    /// Tells the sheet the size of the canvas, in CSS pixels.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.view.size = (width, height);
    }

    /// Shows everything.
    pub fn fit(&mut self) {
        if let Some(bounds) = self.scene.bounds() {
            self.view.fit(bounds);
        }
    }

    /// Moves the sheet with the pointer, by pixels.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.view.pan(dx, dy);
    }

    /// Zooms about a point of the screen.
    pub fn zoom_at(&mut self, x: f64, y: f64, factor: f64) {
        self.view.zoom_at((x, y), factor);
    }

    /// Pixels per grid unit.
    pub fn zoom(&self) -> f64 {
        self.view.zoom
    }

    /// The sheet point at the top left of the screen.
    pub fn origin_x(&self) -> f64 {
        self.view.origin.0
    }

    pub fn origin_y(&self) -> f64 {
        self.view.origin.1
    }

    /// Paints the sheet, and returns how many items it painted.
    pub fn draw(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        pixel_ratio: f64,
    ) -> Result<u32, JsValue> {
        let items = self.items();
        canvas::draw(context, &items, self.view.size, pixel_ratio)?;
        Ok(items.len() as u32)
    }

    /// The display list as text, an item to a line.
    pub fn display_list(&self) -> String {
        dump(&self.items())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_opens_fitted() {
        let mut sheet = Sheet::sample(640.0, 400.0);
        // The same list the golden file of creda_schem holds.
        let golden = include_str!("../../creda_schem/tests/golden/counter.txt");
        assert_eq!(sheet.display_list(), golden);

        let before = sheet.items().len();
        sheet.zoom_at(320.0, 200.0, 8.0);
        assert!(sheet.items().len() < before, "zoomed in, less is on screen");
        sheet.pan(-1.0e6, 0.0);
        assert_eq!(sheet.items().len(), 1, "far away, only the grid");
        sheet.resize(1280.0, 720.0);
        sheet.fit();
        assert!(
            sheet.items().len() > before,
            "larger, so more text is readable"
        );
    }

    #[test]
    fn a_module_that_is_not_sound_does_not_open() {
        let error = |text: &str| Sheet::open(text, 640.0, 400.0).err().unwrap();
        assert!(error("Module(").contains("1:"), "{}", error("Module("));
        let crossed = SAMPLE.replace(
            r#"Wire(id: "w_one", net: "n_one""#,
            r#"Wire(id: "w_one", net: "n_next""#,
        );
        assert_eq!(
            error(&crossed),
            "a wire of `next` reaches step.Y at (8, 8), which is connected to `one`"
        );
    }
}
