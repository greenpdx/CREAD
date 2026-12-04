//! A run's layout for the page: its GDS read in Rust, each cell once, and
//! what a view of it shows given to the page to draw (see
//! `creda_layout::scene`), its layers named, coloured and stacked as its
//! process has them (`creda_layout::tech`), and what the DEF names under a
//! point. The page holds it in a worker; nothing here is ever as large as
//! the chip.

use creda_layout::{Def, Layout, Named, Spec, Tech, solid};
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

#[wasm_bindgen]
impl LayoutView {
    /// A GDS read, of the process `pdk`, drawn in colours of its own and
    /// flat until `read_tech` gives it the process's files (the page has
    /// them from the server): an error if it is not one.
    #[wasm_bindgen(constructor)]
    pub fn new(gds: &[u8], pdk: &str) -> Result<LayoutView, String> {
        let layout = Layout::read(gds, Tech::for_pdk(pdk))?;
        let order = layout.scene.specs.clone();
        Ok(Self {
            layout,
            order,
            named: Vec::new(),
            labels: Vec::new(),
        })
    }

    /// Its process read from its files, either left empty to keep what
    /// is known: its KLayout layer properties (`.lyp`) and its stack (see
    /// `Tech::read_stack`). An error says what is wrong, and changes
    /// nothing.
    pub fn read_tech(&mut self, lyp: &str, stack: &str) -> Result<(), String> {
        let mut tech = self.layout.tech().clone();
        if !lyp.trim().is_empty() {
            tech.read_lyp(lyp)
                .map_err(|why| format!("the .lyp: {why}"))?;
        }
        if !stack.trim().is_empty() {
            tech.read_stack(stack)?;
        }
        self.layout.set_tech(tech);
        Ok(())
    }

    /// What is known of its process, as JSON: `{pdk, named, stacked}`,
    /// whether its layers are named and whether it has a stack for 3D.
    pub fn tech(&self) -> String {
        let tech = self.layout.tech();
        json!({
            "pdk": tech.pdk,
            "named": self.order.iter().any(|&spec| tech.layer(spec).is_some()),
            "stacked": tech.has_stack(),
        })
        .to_string()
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
    /// (`*` drawn, as KLayout's dither): a layer the process does not
    /// name, dotted, in a colour of its own. `z` and `thickness` in microns, null for a layer with no
    /// height in the stack; a pin's thickness nought.
    pub fn layers(&self) -> String {
        let tech = self.layout.tech();
        let rows: Vec<_> = self
            .order
            .iter()
            .enumerate()
            .map(|(at, &spec)| {
                let look = tech.look(spec);
                let stacked = tech.height(spec);
                json!({
                    "z": stacked.map(|found| found.0),
                    "thickness": stacked.map(|found| found.1),
                    "spec": format!("{}/{}", spec.0, spec.1),
                    "name": look.name,
                    "fill": colour(look.fill),
                    "frame": colour(look.frame),
                    "pattern": tech.pattern(look.pattern),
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
        let Some((_, thickness)) = self.layout.tech().height(spec) else {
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
        let mut view = LayoutView::new(&gds, "sky130A").unwrap();
        // Known of nothing until its files are read, as the page reads
        // them from the server.
        let tech: serde_json::Value = serde_json::from_str(&view.tech()).unwrap();
        assert_eq!(
            (tech["named"].clone(), tech["stacked"].clone()),
            (false.into(), false.into())
        );
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../creda_layout/tests/data/");
        let read = |name: &str| std::fs::read_to_string(format!("{data}{name}")).unwrap();
        view.read_tech(&read("sky130.lyp"), &read("sky130A.stack"))
            .unwrap();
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
        assert!(LayoutView::new(b"not a GDS", "sky130A").is_err());
        assert_eq!(
            view.tech(),
            r#"{"named":true,"pdk":"sky130A","stacked":true}"#
        );
    }

    #[test]
    fn another_process_drawn_flat_until_its_files_are_read() {
        let gds = std::fs::read(format!("{FOLDER}top.gds")).unwrap();
        let mut view = LayoutView::new(&gds, "gf180mcuD").unwrap();
        assert_eq!(
            view.tech(),
            r#"{"named":false,"pdk":"gf180mcuD","stacked":false}"#
        );
        let layers: serde_json::Value = serde_json::from_str(&view.layers()).unwrap();
        let rows = layers.as_array().unwrap();
        assert!(
            rows.iter()
                .all(|row| row["name"] == "" && row["z"].is_null())
        );
        let met1 = rows.iter().position(|row| row["spec"] == "68/20").unwrap();
        let b = view.bounds();
        let whole = [b[0], b[1], b[2], b[3]].map(f64::from);
        let raise =
            |view: &LayoutView| view.solid(met1, whole[0], whole[1], whole[2], whole[3], 1e-3);
        assert!(raise(&view).is_empty());

        // Its files: a stack alone, then a .lyp; what is wrong changes nothing.
        assert!(view.read_tech("", "68/20 1 0.5\n").is_ok());
        assert!(!raise(&view).is_empty());
        let said = view.read_tech("<layer-properties>", "").unwrap_err();
        assert!(said.starts_with("the .lyp: "), "{said}");
        assert!(view.read_tech("", "met9 1 1").is_err());
        assert!(!raise(&view).is_empty());
        let lyp = "<layer-properties><properties><fill-color>#123456</fill-color>\
                   <source>M1 68/20@1</source></properties></layer-properties>";
        view.read_tech(lyp, "M1 2 0.25").unwrap();
        let layers: serde_json::Value = serde_json::from_str(&view.layers()).unwrap();
        assert_eq!(layers[met1]["name"], "M1");
        assert_eq!(layers[met1]["fill"], "#123456");
        assert_eq!(layers[met1]["z"], 2.0);
        assert_eq!(
            view.tech(),
            r#"{"named":true,"pdk":"gf180mcuD","stacked":true}"#
        );
    }
}
