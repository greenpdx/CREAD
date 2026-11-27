//! A schematic module being edited on screen: what the page holds.
//!
//! The page tells it the size of the canvas and what the pointer and
//! keys did, and asks it to draw. Everything else is in `creda_schem`.

use creda_schem::draw::dump;
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::library;
use wasm_bindgen::prelude::*;

use crate::canvas;

/// The counter of `tests/projects`, to have something to show before
/// the page can open files.
const SAMPLE: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

/// A string as JSON.
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The names of the starter blocks, in palette order, with commas
/// between.
#[wasm_bindgen]
pub fn blocks() -> String {
    let names: Vec<&str> = library::blocks().iter().map(|block| block.name).collect();
    names.join(",")
}

#[wasm_bindgen]
pub struct Sheet {
    editor: Editor,
}

impl Sheet {
    /// Opens a module from the text of its file, in a view of the given
    /// size that shows all of it. New IDs follow from `seed`.
    pub fn open(text: &str, width: f64, height: f64, seed: u64) -> Result<Sheet, String> {
        let module = read_module(text).map_err(|error| error.to_string())?;
        Ok(Sheet {
            editor: Editor::new(module, width, height, seed)?,
        })
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }
}

#[wasm_bindgen]
impl Sheet {
    /// Opens a module from the text of its `.ron` file.
    #[wasm_bindgen(constructor)]
    pub fn new(text: &str, width: f64, height: f64, seed: f64) -> Result<Sheet, JsError> {
        Sheet::open(text, width, height, seed as u64).map_err(|error| JsError::new(&error))
    }

    /// The sample counter.
    pub fn sample(width: f64, height: f64, seed: f64) -> Sheet {
        Sheet::open(SAMPLE, width, height, seed as u64).expect("the sample is a sound module")
    }

    /// Tells the sheet the size of the canvas, in CSS pixels.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.editor.resize(width, height);
    }

    /// A button went down: 0 the left, 1 the middle, 2 the right.
    pub fn pointer_down(&mut self, x: f64, y: f64, button: u8, shift: bool) {
        let button = match button {
            0 => Button::Left,
            1 => Button::Middle,
            _ => Button::Right,
        };
        self.editor.pointer_down(x, y, button, shift);
    }

    pub fn pointer_move(&mut self, x: f64, y: f64) {
        self.editor.pointer_move(x, y);
    }

    pub fn pointer_up(&mut self, x: f64, y: f64) {
        self.editor.pointer_up(x, y);
    }

    /// Zooms about a point of the screen.
    pub fn wheel(&mut self, x: f64, y: f64, factor: f64) {
        self.editor.wheel(x, y, factor);
    }

    /// A key, by its name as the browser gives it. Returns whether it
    /// meant anything.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        self.editor.key(key, ctrl, shift)
    }

    /// Chooses a tool: `select`, `wire`, or the name of a block to place.
    pub fn set_tool(&mut self, tool: &str) {
        self.editor.set_tool(match tool {
            "select" => Tool::Select,
            "wire" => Tool::Wire,
            block => Tool::Place(block.to_owned()),
        });
    }

    pub fn undo(&mut self) {
        self.editor.undo();
    }

    pub fn redo(&mut self) {
        self.editor.redo();
    }

    /// Shows everything.
    pub fn fit(&mut self) {
        self.editor.fit();
    }

    /// Pixels per grid unit.
    pub fn zoom(&self) -> f64 {
        self.editor.view().zoom
    }

    /// The sheet point at the top left of the screen.
    pub fn origin_x(&self) -> f64 {
        self.editor.view().origin.0
    }

    pub fn origin_y(&self) -> f64 {
        self.editor.view().origin.1
    }

    /// A short account of the editor, as JSON: the tool, what is
    /// selected, the pin under the pointer, why the last gesture was
    /// refused, and how much there is in the module.
    pub fn status(&self) -> String {
        let status = self.editor.status();
        let module = self.editor.module();
        let optional = |text: &Option<String>| text.as_deref().map_or("null".to_owned(), json);
        let selection: Vec<String> = status.selection.iter().map(|id| json(id)).collect();
        format!(
            "{{\"tool\":{},\"selection\":[{}],\"hover\":{},\"message\":{},\"wiring\":{},\"canUndo\":{},\"canRedo\":{},\"instances\":{},\"wires\":{},\"nets\":{}}}",
            json(&status.tool),
            selection.join(","),
            optional(&status.hover),
            optional(&status.message),
            status.wiring,
            status.can_undo,
            status.can_redo,
            module.instances.len(),
            module.geometry.wires.len(),
            module.nets.len(),
        )
    }

    /// The module as the text of its file.
    pub fn text(&self) -> String {
        write_module(self.editor.module())
    }

    /// Paints the sheet, and returns how many items it painted.
    pub fn draw(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        pixel_ratio: f64,
    ) -> Result<u32, JsValue> {
        let items = self.editor.items();
        canvas::draw(context, &items, self.editor.view().size, pixel_ratio)?;
        Ok(items.len() as u32)
    }

    /// The display list as text, an item to a line.
    pub fn display_list(&self) -> String {
        dump(&self.editor.items())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_opens_fitted() {
        let mut sheet = Sheet::open(SAMPLE, 640.0, 400.0, 1).unwrap();
        // The same list the golden file of creda_schem holds.
        let golden = include_str!("../../creda_schem/tests/golden/counter.txt");
        assert_eq!(sheet.display_list(), golden);
        assert_eq!(sheet.text(), SAMPLE);

        let before = sheet.editor().items().len();
        sheet.wheel(320.0, 200.0, 8.0);
        assert!(
            sheet.editor().items().len() < before,
            "zoomed in, less is on screen"
        );
        sheet.resize(1280.0, 720.0);
        sheet.fit();
        assert!(
            sheet.editor().items().len() > before,
            "larger, so more text is readable"
        );
    }

    #[test]
    fn the_page_is_told_what_it_needs() {
        let mut sheet = Sheet::open(SAMPLE, 640.0, 400.0, 1).unwrap();
        assert_eq!(
            sheet.status(),
            r#"{"tool":"select","selection":[],"hover":null,"message":null,"wiring":false,"canUndo":false,"canRedo":false,"instances":4,"wires":9,"nets":2}"#
        );
        // Select the clock port and try to delete it.
        let zoom = sheet.zoom();
        let (x, y) = (
            (1.2 - sheet.origin_x()) * zoom,
            (10.0 - sheet.origin_y()) * zoom,
        );
        sheet.pointer_down(x, y, 0, false);
        sheet.pointer_up(x, y);
        assert!(sheet.key("Delete", false, false));
        assert_eq!(
            sheet.status(),
            r#"{"tool":"select","selection":["p_clk"],"hover":null,"message":"`p_clk` is still connected to instance `count`","wiring":false,"canUndo":false,"canRedo":false,"instances":4,"wires":9,"nets":2}"#
        );
        sheet.set_tool("add");
        assert!(
            sheet
                .status()
                .starts_with(r#"{"tool":"add","selection":[],"#)
        );
        assert_eq!(json("a \"b\"\\\n\t"), r#""a \"b\"\\\n\u0009""#);
        assert_eq!(blocks().split(',').count(), library::blocks().len());
    }

    #[test]
    fn a_module_that_is_not_sound_does_not_open() {
        let error = |text: &str| Sheet::open(text, 640.0, 400.0, 1).err().unwrap();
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
