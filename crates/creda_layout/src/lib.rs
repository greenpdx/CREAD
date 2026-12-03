//! A chip's layout: its GDS read, each cell kept once and a view of it
//! found through an index (`scene`), its layers named and drawn as its
//! process (`tech`) has them, and its DEF's components and pins found in
//! it, to say what is where.

pub mod def;
pub mod gds;
pub mod scene;
pub mod sky130;
pub mod solid;
pub mod stack;
pub mod tech;

use std::collections::HashMap;

pub use def::Def;
pub use gds::{Flat, Library, Shapes, Spec};
pub use scene::{Drawn, Scene};
pub use solid::{solid, triangles};
pub use tech::{Look, Tech};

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

/// A GDS to look at, with what it needs to name its cells. Nothing in it
/// is flattened: a chip of any size is held as its cells, once each.
pub struct Layout {
    pub library: Library,
    pub scene: Scene,
    tech: Tech,
    cell_boxes: HashMap<String, Option<[i32; 4]>>,
}

impl Layout {
    /// A GDS read, drawn as `tech` has its process.
    pub fn read(bytes: &[u8], tech: Tech) -> Result<Self, String> {
        let library = Library::read(bytes)?;
        let scene = Scene::new(&library)?;
        Ok(Self {
            library,
            scene,
            tech,
            cell_boxes: HashMap::new(),
        })
    }

    /// Its process.
    pub fn tech(&self) -> &Tech {
        &self.tech
    }

    /// Drawn as another process has it.
    pub fn set_tech(&mut self, tech: Tech) {
        self.tech = tech;
        self.cell_boxes.clear();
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
            .tech
            .cell_area
            .and_then(|area| self.library.cell_box(cell, Some(area)))
            .or_else(|| self.library.cell_box(cell, None));
        self.cell_boxes.insert(cell.to_owned(), found);
        found
    }

    /// The bounds of everything drawn.
    pub fn bounds(&self) -> Option<[i32; 4]> {
        self.scene
            .bounds()
            .map(|rect| rect.map(|value| value.round() as i32))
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
        for (cell, transform) in self.scene.placements() {
            *placed.entry(key(cell, transform)).or_default() += 1;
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
