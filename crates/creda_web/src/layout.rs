//! A run's layout for the page: its GDS read and flattened in Rust, given
//! to the page a layer at a time to draw, its layers named and coloured
//! as KLayout shows sky130's, and what the DEF names under a point.

use creda_layout::{Def, Layout, Named, Spec, layer, pattern};
use serde_json::json;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct LayoutView {
    layout: Layout,
    /// The layers, in order: each with shapes or texts on it.
    order: Vec<Spec>,
    named: Vec<Named>,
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
        let mut order: Vec<Spec> = layout
            .flat
            .shapes
            .keys()
            .copied()
            .chain(layout.flat.texts.iter().map(|text| text.spec))
            .collect();
        order.sort_unstable();
        order.dedup();
        Ok(Self {
            layout,
            order,
            named: Vec::new(),
        })
    }

    /// The top cell's name.
    pub fn top(&self) -> String {
        self.layout.flat.top.clone()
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
    /// texts}]`, `spec` as `68/20`, `pattern` the fill's rows (`*` drawn,
    /// as KLayout's dither): a layer sky130 does not name, dotted.
    pub fn layers(&self) -> String {
        let rows: Vec<_> = self
            .order
            .iter()
            .map(|&spec| {
                let (name, fill, frame, fills) =
                    layer(spec).unwrap_or(("", fallback(spec), fallback(spec), 2));
                json!({
                    "spec": format!("{}/{}", spec.0, spec.1),
                    "name": name,
                    "fill": colour(fill),
                    "frame": colour(frame),
                    "pattern": pattern(fills),
                    "polygons": self.layout.flat.shapes.get(&spec).map_or(0, |shapes| shapes.len()),
                    "texts": self.layout.flat.texts.iter().filter(|text| text.spec == spec).count(),
                })
            })
            .collect();
        serde_json::Value::from(rows).to_string()
    }

    /// The polygons of the layer at `index` of `layers`, one after another:
    /// how many points, then each point's x and y.
    pub fn polygons(&self, index: usize) -> Vec<i32> {
        let Some(shapes) = self
            .order
            .get(index)
            .and_then(|spec| self.layout.flat.shapes.get(spec))
        else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(shapes.points.len() * 2 + shapes.len());
        for at in 0..shapes.len() {
            let polygon = shapes.polygon(at);
            out.push(polygon.len() as i32);
            out.extend(polygon.iter().flat_map(|&(x, y)| [x, y]));
        }
        out
    }

    /// The texts, as JSON: `[[layer index, text, x, y]]`.
    pub fn texts(&self) -> String {
        let rows: Vec<_> = self
            .layout
            .flat
            .texts
            .iter()
            .map(|text| {
                json!([
                    self.order.binary_search(&text.spec).unwrap_or(0),
                    text.text,
                    text.at.0,
                    text.at.1
                ])
            })
            .collect();
        serde_json::Value::from(rows).to_string()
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
        // Each polygon: its count, then its points.
        let flat = view.polygons(met1);
        let (mut at, mut polygons) = (0, 0);
        while at < flat.len() {
            at += 1 + 2 * flat[at] as usize;
            polygons += 1;
        }
        assert_eq!((at, polygons), (flat.len(), 3839));
        assert!(view.polygons(999).is_empty());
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
