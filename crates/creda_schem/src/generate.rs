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
            side: Default::default(),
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
            side: Default::default(),
        });
    }
    module.geometry.places = places
        .into_iter()
        .map(|(of, x, y)| Place { of, x, y, rot: 0 })
        .collect();
    module.normalize();
    module
}

/// How far apart the rows of [`registers`] are: a register is taller
/// than a gate, and a wire runs back under the first of each row.
pub const REGISTER_ROWS: i32 = 6;

/// A sound module of `columns` by `rows` blocks with registers among
/// them, for measuring a simulation. Every row is a chain: every fourth
/// block, the first among them, is a register on the one clock `clk`,
/// and the rest are inverters. The first register of a row is fed its
/// own output inverted, so it changes on every rising edge, and so does
/// everything after it: every net of the module changes every cycle.
/// Every connection is drawn. There must be two columns at least.
///
/// Nothing resets the registers: powered up as X they stay X, and the
/// module is to be run powered up as zero.
pub fn registers(name: &str, columns: i32, rows: i32) -> Module {
    let columns = columns.max(2);
    let mut module = Module {
        name: name.to_owned(),
        note: format!("{columns} by {rows} blocks with registers, made by rule"),
        geometry: Geometry::default(),
        ..Module::default()
    };
    let one = || Expr::Int(1);
    let clock = "p_clk".to_owned();
    module.ports.push(Port {
        id: clock.clone(),
        name: "clk".into(),
        dir: Dir::In,
        width: one(),
        side: Default::default(),
    });
    let mut wire = |id: String, net: &str, path: Vec<(i32, i32)>| {
        module.geometry.wires.push(Wire {
            id,
            net: net.to_owned(),
            path,
            hand: false,
        });
    };
    let registered = |column: i32| column % 4 == 0;
    // The clock runs along the top, and comes down just left of every
    // column of registers.
    let trunk = -3;
    let furthest = (columns - 1) / 4 * 4 * PITCH.0;
    wire(
        "w_clk".into(),
        &clock,
        vec![(-4, trunk), (furthest - 1, trunk)],
    );
    let mut places = vec![(clock.clone(), -4, trunk)];
    for row in 0..rows {
        let y = row * REGISTER_ROWS;
        let output = format!("p_o{row}");
        places.push((output.clone(), columns * PITCH.0 + 2, y + 1));
        let net = |column: i32| match column + 1 == columns {
            true => output.clone(),
            false => format!("n_{row}x{column}"),
        };
        for column in 0..columns {
            let x = column * PITCH.0;
            let last = column + 1 == columns;
            let out = net(column);
            if !last {
                module.nets.push(Net {
                    id: out.clone(),
                    name: format!("n{row}_{column}"),
                    width: one(),
                    note: String::new(),
                });
            }
            // What this block drives goes to the next: straight to an
            // inverter, and down a step to a register's D, under its
            // clock.
            let next = x + PITCH.0;
            let path = match (last, registered(column + 1)) {
                (true, _) => vec![(x + 4, y + 1), (next + 2, y + 1)],
                (false, false) => vec![(x + 4, y + 1), (next, y + 1)],
                (false, true) => vec![
                    (x + 4, y + 1),
                    (next - 2, y + 1),
                    (next - 2, y + 2),
                    (next, y + 2),
                ],
            };
            wire(format!("w_{row}x{column}"), &out, path);
            let id = format!("u_{row}x{column}");
            let conn = if registered(column) {
                // Its clock, from the row above or from the top.
                let above = if row == 0 {
                    trunk
                } else {
                    y - REGISTER_ROWS + 1
                };
                wire(
                    format!("w_c{row}x{column}"),
                    &clock,
                    vec![(x - 1, above), (x - 1, y + 1), (x, y + 1)],
                );
                let data = match column {
                    // The first of a row: the inverter after it, by a
                    // wire that comes back under the two of them.
                    0 => {
                        let back = net(1);
                        wire(
                            format!("w_f{row}"),
                            &back,
                            vec![
                                (PITCH.0 + 5, y + 1),
                                (PITCH.0 + 5, y + 5),
                                (-2, y + 5),
                                (-2, y + 2),
                                (0, y + 2),
                            ],
                        );
                        back
                    }
                    _ => net(column - 1),
                };
                BTreeMap::from([
                    ("CLK".to_owned(), clock.clone()),
                    ("D".to_owned(), data),
                    ("Q".to_owned(), out),
                ])
            } else {
                BTreeMap::from([("A".to_owned(), net(column - 1)), ("Y".to_owned(), out)])
            };
            module.instances.push(Instance {
                id: id.clone(),
                name: format!("g{row}_{column}"),
                of: if registered(column) { "reg" } else { "not" }.to_owned(),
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
            side: Default::default(),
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

    #[test]
    fn made_registers_are_sound_drawn_whole_and_a_circuit() {
        for (columns, rows) in [(2, 1), (5, 3), (9, 2), (50, 40)] {
            let module = registers("big", columns, rows);
            assert_eq!(module.instances.len(), (columns * rows) as usize);
            let held = module.instances.iter().filter(|each| each.of == "reg");
            assert_eq!(held.count() as i32, (columns + 3) / 4 * rows);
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
