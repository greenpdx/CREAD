//! A chip's layout: its GDS read and flattened by layer, its layers named
//! as the PDK names them, and its DEF's components and pins found in it,
//! to say what is where.

pub mod def;
pub mod gds;
pub mod sky130;
pub mod solid;
pub mod stack;

use std::collections::HashMap;

pub use def::Def;
pub use gds::{Flat, Library, Shapes, Spec};
pub use solid::{solid, triangles};
pub use stack::height;

/// A layer's name, colours and fill pattern in sky130, if it has one
/// there: the pattern a place in `sky130::PATTERNS`.
pub fn layer(spec: Spec) -> Option<(&'static str, u32, u32, usize)> {
    sky130::LAYERS
        .binary_search_by_key(&spec, |&(layer, datatype, ..)| (layer, datatype))
        .ok()
        .map(|at| {
            let (_, _, name, fill, frame, pattern) = sky130::LAYERS[at];
            (name, fill, frame, usize::from(pattern))
        })
}

/// A fill pattern's rows, `*` drawn; solid if there is no such pattern.
pub fn pattern(at: usize) -> &'static [&'static str] {
    sky130::PATTERNS
        .get(at)
        .map_or(sky130::PATTERNS[1].1, |found| found.1)
}

/// The layer standard cells mark their own box with.
pub const CELL_AREA: Spec = (81, 4);

/// A thing with a name, and where it is, in GDS units.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    /// The cell it is, or the pin's net.
    pub what: String,
    /// `component` or `pin`, and a pin's layer.
    pub kind: String,
    pub area: [i32; 4],
}

/// A GDS, flattened, with what it needs to name its cells.
pub struct Layout {
    pub library: Library,
    pub flat: Flat,
    cell_boxes: HashMap<String, Option<[i32; 4]>>,
}

impl Layout {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let library = Library::read(bytes)?;
        let flat = library.flatten()?;
        Ok(Self {
            library,
            flat,
            cell_boxes: HashMap::new(),
        })
    }

    /// GDS units to a micron.
    pub fn per_micron(&self) -> f64 {
        1e-6 / self.library.unit
    }

    /// A cell's own box: what it marks as its area if it does, else all
    /// of it.
    pub fn cell_box(&mut self, cell: &str) -> Option<[i32; 4]> {
        if let Some(found) = self.cell_boxes.get(cell) {
            return *found;
        }
        let found = self
            .library
            .cell_box(cell, Some(CELL_AREA))
            .or_else(|| self.library.cell_box(cell, None));
        self.cell_boxes.insert(cell.to_owned(), found);
        found
    }

    /// The bounds of everything drawn.
    pub fn bounds(&self) -> Option<[i32; 4]> {
        let mut bounds: Option<[i32; 4]> = None;
        for shapes in self.flat.shapes.values() {
            for &(x, y) in &shapes.points {
                let b = bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
        bounds
    }

    /// The DEF's components and pins, where they are in the GDS. A
    /// component is found if the top cell places its cell turned as it
    /// says, its box where it says: the names of those not found come
    /// second.
    pub fn named(&mut self, def: &Def) -> (Vec<Named>, Vec<String>) {
        let scale = self.per_micron() / def.per_micron;
        let scaled = |value: i32| (f64::from(value) * scale).round() as i32;
        let key = |cell: &str, t: &gds::Transform| {
            (
                cell.to_owned(),
                [t.a, t.b, t.c, t.d].map(|v| v.round() as i8),
                t.e.round() as i64,
                t.f.round() as i64,
            )
        };
        let mut placed: HashMap<_, usize> = HashMap::new();
        for instance in &self.flat.instances {
            *placed
                .entry(key(&instance.cell, &instance.transform))
                .or_default() += 1;
        }
        let mut named = Vec::new();
        let mut missing = Vec::new();
        for component in &def.components {
            let at = (scaled(component.at.0), scaled(component.at.1));
            let found = self
                .cell_box(&component.cell)
                .and_then(|cell_box| def::placed(cell_box, at, &component.orient));
            let Some((transform, area)) = found else {
                missing.push(component.name.clone());
                continue;
            };
            match placed.get_mut(&key(&component.cell, &transform)) {
                Some(count) if *count > 0 => *count -= 1,
                _ => missing.push(component.name.clone()),
            }
            named.push(Named {
                name: component.name.clone(),
                what: component.cell.clone(),
                kind: "component".to_owned(),
                area,
            });
        }
        for pin in &def.pins {
            named.push(Named {
                name: pin.name.clone(),
                what: pin.net.clone(),
                kind: format!("pin {} {}", pin.layer, pin.direction.to_lowercase())
                    .trim()
                    .to_owned(),
                area: pin.area.map(scaled),
            });
        }
        (named, missing)
    }
}
