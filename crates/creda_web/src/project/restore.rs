//! A project put back as it was left in the browser: what it was last
//! read or written as, so that what was not saved still shows as not
//! saved, and where the sheet was looked at.

use std::collections::BTreeMap;

use wasm_bindgen::prelude::*;

use super::Project;

#[wasm_bindgen]
impl Project {
    /// The files as they were last read or written, as JSON: each path
    /// and its text. With [`Project::set_saved_json`], what makes a
    /// project put back from its files unsaved where it was.
    pub fn saved_json(&self) -> String {
        serde_json::to_string(&self.saved).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Takes these as the files last read or written: the project is
    /// then unsaved wherever its files differ from them.
    pub fn set_saved_json(&mut self, json: &str) -> Result<(), JsError> {
        let saved: BTreeMap<String, String> =
            serde_json::from_str(json).map_err(|error| JsError::new(&error.to_string()))?;
        self.saved = saved;
        Ok(())
    }

    /// Puts the view back: pixels per grid unit, and the sheet point at
    /// the top left of the screen. A zoom that is not a number, or not
    /// more than zero, leaves it as it is.
    pub fn set_view(&mut self, zoom: f64, x: f64, y: f64) {
        if !(zoom.is_finite() && zoom > 0.0 && x.is_finite() && y.is_finite()) {
            return;
        }
        self.work.edit(|editor| {
            let view = editor.view_mut();
            view.zoom = zoom;
            view.origin = (x, y);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_back_unsaved_and_where_it_was_looked_at() {
        let mut project = Project::blank("kept", 800.0, 600.0, 1).unwrap();
        let saved = project.saved_json();
        assert!(!project.dirty());
        // As the page puts it back: its files now, then what was saved.
        let mut changed: BTreeMap<String, String> = serde_json::from_str(&saved).unwrap();
        changed.insert("modules/extra.ron".to_owned(), "not saved".to_owned());
        project
            .set_saved_json(&serde_json::to_string(&changed).unwrap())
            .unwrap();
        assert!(project.dirty(), "differs from what was saved");
        project.set_saved_json(&saved).unwrap();
        assert!(!project.dirty());

        project.set_view(3.5, -12.0, 40.0);
        assert_eq!(
            (project.zoom(), project.origin_x(), project.origin_y()),
            (3.5, -12.0, 40.0)
        );
        project.set_view(f64::NAN, 0.0, 0.0);
        assert_eq!(project.zoom(), 3.5);
    }
}
