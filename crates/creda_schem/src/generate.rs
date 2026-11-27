//! Schematics made by rule, for measuring how the editor does on large
//! ones.

use std::collections::BTreeMap;

use crate::expr::Expr;
use crate::model::{Dir, Geometry, Instance, Module, Net, Place, Port, Wire};

/// How far apart the gates of [`grid`] are, across and down.
pub const PITCH: (i32, i32) = (8, 5);

/// A sound module of `columns` by `rows` gates, each fed by the gate to
/// its left and, below the first row, by the one above it. Every
/// connection is drawn. It has `columns * rows` instances, about twice
/// as many wires, and a port at each end of every row.
pub fn grid(name: &str, columns: i32, rows: i32) -> Module {
    let mut module = Module {
        name: name.to_owned(),
        note: format!("{columns} by {rows} gates, made by rule"),
        geometry: Geometry::default(),
        ..Module::default()
    };
    let one = || Expr::Int(1);
    let mut wire = |id: String, net: &str, path: Vec<(i32, i32)>| {
        module.geometry.wires.push(Wire {
            id,
            net: net.to_owned(),
            path,
            hand: false,
        });
    };
    let mut places = Vec::new();
    for row in 0..rows {
        let y = row * PITCH.1;
        let input = format!("p_i{row}");
        let output = format!("p_o{row}");
        module.ports.push(Port {
            id: input.clone(),
            name: format!("in{row}"),
            dir: Dir::In,
            width: one(),
        });
        places.push((input.clone(), -4, y + 1));
        places.push((output.clone(), columns * PITCH.0 + 2, y + 1));
        for column in 0..columns {
            let x = column * PITCH.0;
            // What this gate drives: the next in the row, or the port.
            let last = column + 1 == columns;
            let out = if last {
                output.clone()
            } else {
                format!("n_{row}x{column}")
            };
            if !last {
                module.nets.push(Net {
                    id: out.clone(),
                    name: format!("n{row}_{column}"),
                    width: one(),
                    note: String::new(),
                });
            }
            let left = if column == 0 {
                input.clone()
            } else {
                format!("n_{row}x{}", column - 1)
            };
            let mut conn = BTreeMap::from([("A".to_owned(), left), ("Y".to_owned(), out.clone())]);
            if row > 0 {
                // The gate above drives this one too, by a branch off
                // its wire that comes down between the rows.
                let above = if last {
                    format!("p_o{}", row - 1)
                } else {
                    format!("n_{}x{column}", row - 1)
                };
                wire(
                    format!("w_b{row}x{column}"),
                    &above,
                    vec![
                        (x + 6, y - 4),
                        (x + 6, y - 1),
                        (x - 1, y - 1),
                        (x - 1, y + 2),
                        (x, y + 2),
                    ],
                );
                conn.insert("B".to_owned(), above);
            }
            wire(
                format!("w_{row}x{column}"),
                &out,
                vec![
                    (x + 4, y + 1),
                    (x + PITCH.0 + if last { 2 } else { 0 }, y + 1),
                ],
            );
            if column == 0 {
                wire(format!("w_i{row}"), &input, vec![(-4, y + 1), (0, y + 1)]);
            }
            let id = format!("u_{row}x{column}");
            module.instances.push(Instance {
                id: id.clone(),
                name: format!("g{row}_{column}"),
                of: if row == 0 { "not" } else { "and" }.to_owned(),
                params: BTreeMap::new(),
                conn,
                note: String::new(),
            });
            places.push((id, x, y));
        }
        module.ports.push(Port {
            id: output,
            name: format!("out{row}"),
            dir: Dir::Out,
            width: one(),
        });
    }
    module.geometry.places = places
        .into_iter()
        .map(|(of, x, y)| Place { of, x, y, rot: 0 })
        .collect();
    module.normalize();
    module
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{dangling_ends, disagreements, unrouted};
    use crate::model::Project;
    use crate::symbol::LibrarySymbols;

    #[test]
    fn a_made_grid_is_sound_drawn_whole_and_a_circuit() {
        for (columns, rows) in [(1, 1), (2, 3), (50, 40)] {
            let module = grid("big", columns, rows);
            assert_eq!(module.instances.len(), (columns * rows) as usize);
            assert_eq!(module.problems(), Vec::<String>::new());
            assert_eq!(
                disagreements(&module, &LibrarySymbols),
                Vec::<String>::new()
            );
            assert_eq!(dangling_ends(&module, &LibrarySymbols), []);
            assert_eq!(unrouted(&module, &LibrarySymbols), []);
            let project = Project {
                name: "big".into(),
                top: "big".into(),
                modules: BTreeMap::from([("big".to_owned(), module)]),
            };
            crate::lower(&project).unwrap();
        }
    }
}
