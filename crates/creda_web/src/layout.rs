//! A run's layout for the page: its GDS read in Rust, each cell once, and
//! what a view of it shows given to the page to draw (see
//! `creda_layout::scene`), its layers named and coloured as KLayout shows
//! sky130's, and what the DEF names under a point. The page holds it in a
//! worker; nothing here is ever as large as the chip.

use creda_layout::{Def, Layout, Named, Spec, height, layer, pattern, solid};
use serde_json::json;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct LayoutView {
    layout: Layout,
    /// The layers, in order: each with shapes or texts on it.
    order: Vec<Spec>,
    named: Vec<Named>,
    /// The labels of the last view drawn.
    labels: Vec<(usize, String, i32, i32)>,
}

fn colour(value: u32) -> String {
    format!("#{value:06x}")
}

/// A layer with no name in sky130, a colour of its own all the same.
fn fallback(spec: Spec) -> u32 {
    let hash = (u32::from(spec.0).wrapping_mul(2_654_435_761)
        ^ u32::from(spec.1).wrapping_mul(40_503))
        >> 8;
    0x40_40_40 | (hash & 0xbf_bf_bf)
}

#[wasm_bindgen]
impl LayoutView {
    /// A GDS read: an error if it is not one.
    #[wasm_bindgen(constructor)]
    pub fn new(gds: &[u8]) -> Result<LayoutView, String> {
        let layout = Layout::read(gds)?;
        let order = layout.scene.specs.clone();
        Ok(Self {
            layout,
            order,
            named: Vec::new(),
            labels: Vec::new(),
        })
    }

    /// The top cell's name.
    pub fn top(&self) -> String {
        self.layout.scene.top().to_owned()
    }

    /// GDS units to a micron.
    pub fn per_micron(&self) -> f64 {
        self.layout.per_micron()
    }

    /// `[x0, y0, x1, y1]` of everything drawn, in GDS units; empty if
    /// nothing is.
    pub fn bounds(&self) -> Vec<i32> {
        self.layout.bounds().map(Vec::from).unwrap_or_default()
    }

    /// The layers, as JSON: `[{spec, name, fill, frame, pattern, polygons,
    /// texts, z, thickness}]`, `spec` as `68/20`, `pattern` the fill's rows
    /// (`*` drawn, as KLayout's dither): a layer sky130 does not name,
    /// dotted. `z` and `thickness` in microns, null for a layer with no
    /// height in the stack; a pin's thickness nought.
    pub fn layers(&self) -> String {
        let rows: Vec<_> = self
            .order
            .iter()
            .enumerate()
            .map(|(at, &spec)| {
                let (name, fill, frame, fills) =
                    layer(spec).unwrap_or(("", fallback(spec), fallback(spec), 2));
                let stacked = height(spec);
                json!({
                    "z": stacked.map(|found| found.0),
                    "thickness": stacked.map(|found| found.1),
                    "spec": format!("{}/{}", spec.0, spec.1),
                    "name": name,
                    "fill": colour(fill),
                    "frame": colour(frame),
                    "pattern": pattern(fills),
                    "polygons": self.layout.scene.polygons[at],
                    "texts": self.layout.scene.labels[at],
                })
            })
            .collect();
        serde_json::Value::from(rows).to_string()
    }

    /// What a view of `[x0, y0, x1, y1]` shows, `per_pixel` GDS units a
    /// pixel, packed: how many polygons, how many layers; for each layer
    /// how many numbers, then its polygons (how many points, then each x
    /// and y); how many numbers, then the cells drawn as their boxes (x0,
    /// y0, x1, y1 each). Labels too if asked for: `drawn_labels`.
    pub fn draw(
        &mut self,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        per_pixel: f64,
        labels: bool,
    ) -> Vec<i32> {
        let drawn = self.layout.scene.draw([x0, y0, x1, y1], per_pixel, labels);
        let mut out =
            Vec::with_capacity(drawn.points * 2 + drawn.polygons + drawn.layers.len() + 4);
        out.push(drawn.polygons as i32);
        out.push(drawn.layers.len() as i32);
        for layer in &drawn.layers {
            out.push(layer.len() as i32);
            out.extend_from_slice(layer);
        }
        out.push(drawn.boxes.len() as i32);
        out.extend_from_slice(&drawn.boxes);
        self.labels = drawn.labels;
        out
    }

    /// The labels of the last view drawn, as JSON: `[[layer index, text,
    /// x, y]]`.
    pub fn drawn_labels(&self) -> String {
        let rows: Vec<_> = self
            .labels
            .iter()
            .map(|(layer, text, x, y)| json!([layer, text, x, y]))
            .collect();
        serde_json::Value::from(rows).to_string()
    }

    /// The layer at `index` of `layers` raised into solids, for 3D, as much
    /// of it as a view of `[x0, y0, x1, y1]` shows at `per_pixel`: its
    /// triangles, each point x and y in GDS units and 0 at the bottom or 1
    /// at the top; empty if it has no height.
    pub fn solid(
        &self,
        index: usize,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        per_pixel: f64,
    ) -> Vec<f32> {
        let Some(&spec) = self.order.get(index) else {
            return Vec::new();
        };
        let Some((_, thickness)) = height(spec) else {
            return Vec::new();
        };
        let drawn = self.layout.scene.draw([x0, y0, x1, y1], per_pixel, false);
        let shapes = creda_layout::scene::shapes(&drawn.layers[index]);
        solid(&shapes, thickness == 0.0)
    }

    /// The DEF read beside it: `{"components", "pins", "missing": [names]}`,
    /// those missing being components not where the GDS places their cells.
    pub fn read_def(&mut self, text: &str) -> Result<String, String> {
        let def = Def::read(text)?;
        let (named, missing) = self.layout.named(&def);
        self.named = named;
        Ok(json!({
            "design": def.design,
            "components": def.components.len(),
            "pins": def.pins.len(),
            "missing": missing,
        })
        .to_string())
    }

    /// What the DEF names at a point, in GDS units, as JSON, the smallest
    /// first: `[{name, what, kind, area}]`.
    pub fn at(&self, x: f64, y: f64) -> String {
        let mut found: Vec<&Named> = self
            .named
            .iter()
            .filter(|each| {
                f64::from(each.area[0]) <= x
                    && x <= f64::from(each.area[2])
                    && f64::from(each.area[1]) <= y
                    && y <= f64::from(each.area[3])
            })
            .collect();
        found.sort_by_key(|each| {
            i64::from(each.area[2] - each.area[0]) * i64::from(each.area[3] - each.area[1])
        });
        let rows: Vec<_> = found.iter().map(|each| json!({"name": each.name, "what": each.what, "kind": each.kind, "area": each.area})).collect();
        serde_json::Value::from(rows).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers_count(view: &LayoutView) -> usize {
        serde_json::from_str::<serde_json::Value>(&view.layers())
            .unwrap()
            .as_array()
            .unwrap()
            .len()
    }

    const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/flow/adder4/");

    #[test]
    fn the_adder_as_the_page_has_it() {
        let gds = std::fs::read(format!("{FOLDER}top.gds")).unwrap();
        let mut view = LayoutView::new(&gds).unwrap();
        assert_eq!(view.top(), "top");
        assert!((view.per_micron() - 1000.0).abs() < 1e-9);
        let layers: serde_json::Value = serde_json::from_str(&view.layers()).unwrap();
        let met1 = layers
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["name"] == "met1.drawing")
            .unwrap();
        assert_eq!(layers[met1]["spec"], "68/20");
        assert_eq!(layers[met1]["fill"], "#0000ff");
        // met1 hatched as KLayout hatches it; the cells' area markers hollow.
        assert_eq!(layers[met1]["pattern"][0], "...*...*...*...*");
        let area = layers
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["spec"] == "81/4")
            .unwrap();
        assert!(
            area["pattern"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| !row.as_str().unwrap().contains('*'))
        );
        assert_eq!(layers[met1]["polygons"], 3839);
        // The whole of it, near enough to see every polygon: met1's, each
        // its count then its points; no cell a box.
        let b = view.bounds();
        let (x0, y0, x1, y1) = (
            f64::from(b[0]),
            f64::from(b[1]),
            f64::from(b[2]),
            f64::from(b[3]),
        );
        let packed = view.draw(x0, y0, x1, y1, 1e-3, true);
        let count = packed[1] as usize;
        assert_eq!(count, layers_count(&view));
        let mut at = 2;
        let mut met1_polygons = None;
        for index in 0..count {
            let length = packed[at] as usize;
            let flat = &packed[at + 1..at + 1 + length];
            if index == met1 {
                let (mut i, mut polygons) = (0, 0);
                while i < flat.len() {
                    i += 1 + 2 * flat[i] as usize;
                    polygons += 1;
                }
                assert_eq!(i, flat.len());
                met1_polygons = Some(polygons);
            }
            at += 1 + length;
        }
        assert_eq!(met1_polygons, Some(3839));
        assert_eq!(packed[at], 0, "no boxes");
        assert_eq!(at + 1, packed.len());
        let labels: serde_json::Value = serde_json::from_str(&view.drawn_labels()).unwrap();
        assert!(!labels.as_array().unwrap().is_empty());
        // In the stack: met1 a solid, its pins a sheet on it, the cells'
        // area markers none.
        assert_eq!(layers[met1]["z"], 1.3761);
        assert_eq!(layers[met1]["thickness"], 0.36);
        let pins = layers
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["spec"] == "68/16")
            .unwrap();
        assert_eq!(layers[pins]["z"], 1.7361);
        assert_eq!(layers[pins]["thickness"], 0.0);
        assert_eq!(area["z"], serde_json::Value::Null);
        let raised = view.solid(met1, x0, y0, x1, y1, 1e-3);
        let tops = raised.chunks(3).filter(|point| point[2] == 1.0).count();
        assert!(raised.len().is_multiple_of(9) && tops * 2 == raised.len() / 3 && tops > 3839 * 6);
        assert!(
            view.solid(pins, x0, y0, x1, y1, 1e-3)
                .chunks(3)
                .all(|point| point[2] == 1.0)
        );
        let marker = layers
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["spec"] == "81/4")
            .unwrap();
        assert!(
            view.solid(marker, x0, y0, x1, y1, 1e-3).is_empty()
                && view.solid(999, x0, y0, x1, y1, 1e-3).is_empty()
        );
        let def = std::fs::read_to_string(format!("{FOLDER}top.def")).unwrap();
        let said: serde_json::Value = serde_json::from_str(&view.read_def(&def).unwrap()).unwrap();
        assert_eq!(said["missing"], serde_json::json!([]));
        // 16 pins; power and ground each with two shapes.
        assert_eq!(said["pins"], 18);
        // A component's middle: it, named.
        let first = &view.named[0];
        let middle = (
            f64::from(first.area[0] + first.area[2]) / 2.0,
            f64::from(first.area[1] + first.area[3]) / 2.0,
        );
        let here: serde_json::Value = serde_json::from_str(&view.at(middle.0, middle.1)).unwrap();
        assert_eq!(here[0]["name"], first.name.as_str());
        assert_eq!(view.at(-1e9, -1e9), "[]");
        assert!(LayoutView::new(b"not a GDS").is_err());
        assert_eq!(fallback((68, 99)) & 0x40_40_40, 0x40_40_40);
    }
}
