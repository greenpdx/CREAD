//! Draws a module that has its connections and no drawing: where each
//! port and block goes, and a wire for each connection.
//!
//! The blocks go in columns by how far they are from the inputs, the
//! inputs on the left and the outputs on the right. A register starts
//! again from the left: what it gives is ready at the clock, as an input
//! is. Within a column a block is put level with what drives it, where
//! there is room.
//!
//! Each net has a column of its own in the gap to the right of what
//! drives it. A wire to the next column goes along that and in. A wire
//! further on, or back, or one that would touch another going in,
//! goes down to a row of its own below everything, along, and up a
//! column of its own in the gap before what it goes to. No two nets share a column or a row, so a wire meets another of
//! another net only where they cross.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Dir, Geometry, Id, Module, Place, Wire};
use crate::symbol::{Symbols, WIDTH};

/// The blocks that hold what they give until a clock or an enable: a
/// column after them starts again from the left.
const STORAGE: [&str; 4] = ["reg", "latch", "sr_latch", "ram"];

/// Space left of the first column of tracks in a gap, and right of the
/// last.
const MARGIN: i32 = 2;

/// Rows between one block and the next in a column: room for its name.
const BETWEEN: i32 = 3;

/// Where something connects: a point, and the column it is in.
#[derive(Clone, Copy)]
struct End {
    at: (i32, i32),
    column: usize,
}

/// Draws the module: places every port and instance, and makes a wire
/// for each pin connected and each port. Whatever drawing it had is
/// replaced.
pub fn lay_out(module: &mut Module, symbols: &dyn Symbols) -> Result<(), String> {
    // A state machine is drawn as its states are placed, not by this.
    if module.fsm.is_some() {
        return Ok(());
    }
    // By ID, as a file keeps them: the same drawing however they came.
    let mut instances = module.instances.clone();
    instances.sort_by(|a, b| a.id.cmp(&b.id));
    let symbol_of = |index: usize| {
        symbols
            .symbol_of(&instances[index])
            .ok_or_else(|| format!("there is no block or module `{}`", instances[index].of))
    };
    let shapes = (0..instances.len())
        .map(symbol_of)
        .collect::<Result<Vec<_>, String>>()?;

    // What drives each signal: an input port, or an instance's output.
    let mut driver: BTreeMap<Id, Option<usize>> = BTreeMap::new();
    for port in &module.ports {
        if port.dir != Dir::Out {
            driver.insert(port.id.clone(), None);
        }
    }
    for (index, instance) in instances.iter().enumerate() {
        for pin in shapes[index].pins.iter().filter(|pin| pin.dir == Dir::Out) {
            if let Some(signal) = instance.conn.get(&pin.name) {
                driver.entry(signal.clone()).or_insert(Some(index));
            }
        }
    }

    // The column of each instance: one past the furthest of what drives
    // it, storage counting as the inputs do.
    let mut column = vec![1usize; instances.len()];
    for _ in 0..=instances.len() {
        let mut changed = false;
        for (index, instance) in instances.iter().enumerate() {
            let inputs = shapes[index].pins.iter().filter(|pin| pin.dir != Dir::Out);
            let mut furthest = 0;
            for pin in inputs {
                let Some(signal) = instance.conn.get(&pin.name) else {
                    continue;
                };
                if let Some(Some(from)) = driver.get(signal)
                    && !STORAGE.contains(&instances[*from].of.as_str())
                {
                    furthest = furthest.max(column[*from]);
                }
            }
            let wanted = furthest + 1;
            if wanted != column[index] && wanted <= instances.len() + 1 {
                column[index] = wanted;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let last = column.iter().copied().max().unwrap_or(0) + 1;

    // How many nets each gap carries, to make it wide enough: one track
    // for each net driven from the column before it, and one for each
    // net that comes into the column after it from further away.
    let mut sources: Vec<BTreeSet<Id>> = vec![BTreeSet::new(); last + 1];
    let mut arrivals: Vec<BTreeSet<Id>> = vec![BTreeSet::new(); last + 1];
    let column_of = |signal: &Id| match driver.get(signal) {
        Some(Some(index)) => Some(column[*index]),
        Some(None) => Some(0),
        None => None,
    };
    let mut sinks: Vec<(Id, usize, String)> = Vec::new();
    for (index, instance) in instances.iter().enumerate() {
        for pin in shapes[index].pins.iter().filter(|pin| pin.dir != Dir::Out) {
            if let Some(signal) = instance.conn.get(&pin.name) {
                sinks.push((
                    signal.clone(),
                    column[index],
                    format!("{index}:{}", pin.name),
                ));
            }
        }
    }
    for port in module.ports.iter().filter(|port| port.dir == Dir::Out) {
        sinks.push((port.id.clone(), last, format!("port:{}", port.id)));
    }
    for (signal, to, _) in &sinks {
        if let Some(from) = column_of(signal) {
            // A track to come in by, even to the next column: one that
            // cannot go straight there comes the long way.
            sources[from].insert(signal.clone());
            arrivals[to - 1].insert(signal.clone());
        }
    }

    // Where each column is: the gap after column c holds the tracks of
    // the nets driven from it, then those of the nets coming into c + 1.
    let mut left = vec![0i32; last + 1];
    let mut track: BTreeMap<(usize, Id, bool), i32> = BTreeMap::new();
    let mut x = 4;
    for c in 0..=last {
        left[c] = x;
        // As wide as the widest symbol in it.
        let widest = (0..instances.len())
            .filter(|index| column[*index] == c)
            .map(|index| shapes[index].width)
            .max()
            .unwrap_or(WIDTH);
        let right = if c == 0 || c == last { x } else { x + widest };
        let mut at = right + MARGIN;
        for signal in &sources[c] {
            track.insert((c, signal.clone(), false), at);
            at += 1;
        }
        for signal in &arrivals[c] {
            track.insert((c, signal.clone(), true), at);
            at += 1;
        }
        x = at + MARGIN;
    }

    // Down each column: inputs and outputs every two rows, and each
    // block level with what drives its first input, if there is room.
    let mut places: Vec<Place> = Vec::new();
    let mut out_of: BTreeMap<Id, (i32, i32)> = BTreeMap::new();
    let mut y = 2;
    for port in module.ports.iter().filter(|port| port.dir != Dir::Out) {
        places.push(Place {
            of: port.id.clone(),
            x: left[0],
            y,
            rot: 0,
        });
        out_of.insert(port.id.clone(), (left[0], y));
        y += 2;
    }
    let mut bottom = y;
    let mut at: BTreeMap<usize, (i32, i32)> = BTreeMap::new();
    #[allow(clippy::needless_range_loop)]
    for c in 1..last {
        let mut free = 2;
        let mut here: Vec<usize> = (0..instances.len()).filter(|i| column[*i] == c).collect();
        let level = |index: &usize| -> i32 {
            let first = shapes[*index]
                .pins
                .iter()
                .filter(|pin| pin.dir != Dir::Out)
                .find_map(|pin| {
                    let signal = instances[*index].conn.get(&pin.name)?;
                    let (_, from) = out_of.get(signal)?;
                    Some(from - pin.dy)
                });
            first.unwrap_or(0)
        };
        let levels: BTreeMap<usize, i32> =
            here.iter().map(|index| (*index, level(index))).collect();
        here.sort_by_key(|index| (levels[index], *index));
        for index in here {
            let y = levels[&index].max(free);
            at.insert(index, (left[c], y));
            places.push(Place {
                of: instances[index].id.clone(),
                x: left[c],
                y,
                rot: 0,
            });
            for pin in shapes[index].pins.iter().filter(|pin| pin.dir == Dir::Out) {
                if let Some(signal) = instances[index].conn.get(&pin.name) {
                    out_of
                        .entry(signal.clone())
                        .or_insert((left[c] + pin.dx, y + pin.dy));
                }
            }
            free = y + shapes[index].height + BETWEEN;
        }
        bottom = bottom.max(free);
    }
    // The outputs, each level with what drives it where there is room.
    let mut free = 2;
    let mut outputs: Vec<_> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::Out)
        .collect();
    outputs.sort_by_key(|port| out_of.get(&port.id).map_or(0, |at| at.1));
    let mut sink_at: BTreeMap<String, End> = BTreeMap::new();
    for port in outputs {
        let y = out_of.get(&port.id).map_or(0, |at| at.1).max(free);
        places.push(Place {
            of: port.id.clone(),
            x: left[last],
            y,
            rot: 0,
        });
        sink_at.insert(
            format!("port:{}", port.id),
            End {
                at: (left[last], y),
                column: last,
            },
        );
        free = y + 2;
        bottom = bottom.max(free);
    }
    for (index, instance) in instances.iter().enumerate() {
        let (x, y) = at[&index];
        let _ = instance;
        for pin in shapes[index].pins.iter().filter(|pin| pin.dir != Dir::Out) {
            sink_at.insert(
                format!("{index}:{}", pin.name),
                End {
                    at: (x + pin.dx, y + pin.dy),
                    column: column[index],
                },
            );
        }
    }

    // The driving pins in each column, by row, with their nets: a wire
    // that turns at a row where another net leaves its column would
    // touch it. A net that nothing reads has no wire, so no track, and
    // leaves nothing to touch.
    let mut leaving: BTreeMap<(usize, i32), Vec<Id>> = BTreeMap::new();
    for (signal, from) in &out_of {
        if let Some(c) = column_of(signal)
            && sources[c].contains(signal)
        {
            leaving.entry((c, from.1)).or_default().push(signal.clone());
        }
    }

    // The wires: for each connection, from what drives it.
    let mut rows: BTreeMap<Id, i32> = BTreeMap::new();
    let mut wires: Vec<Wire> = Vec::new();
    let mut count: BTreeMap<Id, usize> = BTreeMap::new();
    // The IDs given so far: a net's stem and number run together, so
    // wire 21 of `n_a2` and wire 1 of `n_a21` would read alike.
    let mut given: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (signal, _, key) in &sinks {
        let (Some(from), Some(c)) = (out_of.get(signal), column_of(signal)) else {
            continue;
        };
        let to = sink_at[key];
        let own = track[&(c, signal.clone(), false)];
        // Straight on, if nothing that leaves the same column at the row
        // it goes in at has its track beyond this one.
        let clear = to.column == c + 1
            && leaving.get(&(c, to.at.1)).is_none_or(|others| {
                others
                    .iter()
                    .filter(|other| *other != signal)
                    .all(|other| track[&(c, other.clone(), false)] < own)
            });
        let path = if clear {
            vec![*from, (own, from.1), (own, to.at.1), to.at]
        } else {
            let next = bottom + 1 + rows.len() as i32;
            let row = *rows.entry(signal.clone()).or_insert(next);
            let into = track[&(to.column - 1, signal.clone(), true)];
            vec![
                *from,
                (own, from.1),
                (own, row),
                (into, row),
                (into, to.at.1),
                to.at,
            ]
        };
        let number = count.entry(signal.clone()).or_insert(0);
        let stem: String = signal
            .chars()
            .skip_while(|c| *c != '_')
            .filter(char::is_ascii_alphanumeric)
            .collect();
        let id = loop {
            *number += 1;
            let id = format!("w_{stem}{number}");
            if given.insert(id.clone()) {
                break id;
            }
        };
        wires.push(Wire {
            id,
            net: signal.clone(),
            path: straightened(path),
            hand: false,
        });
    }
    // In the order a file keeps them.
    places.sort_by(|a, b| a.of.cmp(&b.of));
    wires.sort_by(|a, b| a.id.cmp(&b.id));
    module.geometry = Geometry { places, wires };
    Ok(())
}

/// A path without points that go nowhere or are in a straight line
/// between their neighbours.
fn straightened(path: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    let mut kept: Vec<(i32, i32)> = Vec::new();
    for point in path {
        if kept.last() == Some(&point) {
            continue;
        }
        if kept.len() >= 2 {
            let (a, b) = (kept[kept.len() - 2], kept[kept.len() - 1]);
            let along = (a.0 == b.0 && b.0 == point.0) || (a.1 == b.1 && b.1 == point.1);
            if along {
                kept.pop();
            }
        }
        kept.push(point);
    }
    kept
}
