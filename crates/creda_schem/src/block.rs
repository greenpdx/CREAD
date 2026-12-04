//! Making a block of what is selected: the instances chosen in a module
//! move to a new module, an instance of that stands where they were,
//! and the circuit is the same as before.
//!
//! The nets say what the new module's ports are. A net that only the
//! chosen instances are on goes with them. A net that something else is
//! on too, or that is a port of the module, becomes a port of the new
//! one: an output if one of the chosen drives it, an input otherwise.
//!
//! The drawing follows as far as it can be made to plainly. Inside, the
//! chosen instances are where they were, with the wires that ran among
//! them; a new port is joined to a pin by one bend if that touches
//! nothing it should not. Outside, a wire that reached a chosen pin is
//! led to the new instance's pin the same way. A wire that cannot be is
//! left out, and the connection it drew is listed with whatever else is
//! not yet drawn.

use std::collections::{BTreeMap, BTreeSet};

use crate::expr::Expr;
use crate::geometry::disagreements;
use crate::model::{Dir, Id, Instance, Module, Place, Port, Probe, Side, Wire, fresh_id};
use crate::symbol::{Parts, Symbols, pin_points, placed};

/// What making a block gives.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Made {
    /// The new module.
    pub child: Module,
    /// The module the selection was in, with an instance of the new one
    /// in its place.
    pub parent: Module,
    /// The ID of that instance.
    pub instance: Id,
    /// The nets that went into the new module whole, by ID: they have
    /// the same IDs there.
    pub inside: BTreeSet<Id>,
}

type Point = (i32, i32);

/// The corners of a path from one point to another along the grid, the
/// longer way first, the start left out.
fn elbow(from: Point, to: Point) -> Vec<Point> {
    if from == to {
        Vec::new()
    } else if from.0 == to.0 || from.1 == to.1 {
        vec![to]
    } else if (to.0 - from.0).abs() >= (to.1 - from.1).abs() {
        vec![(to.0, from.1), to]
    } else {
        vec![(from.0, to.1), to]
    }
}

/// The same the other way round: the shorter way first.
fn elbow_other(from: Point, to: Point) -> Vec<Point> {
    if from.0 == to.0 || from.1 == to.1 {
        elbow(from, to)
    } else if (to.0 - from.0).abs() >= (to.1 - from.1).abs() {
        vec![(from.0, to.1), to]
    } else {
        vec![(to.0, from.1), to]
    }
}

/// Everything wrong with a module's form and between its drawing and
/// its netlist.
fn faults(module: &Module, symbols: &dyn Symbols) -> BTreeSet<String> {
    let mut faults: BTreeSet<String> = module.problems().into_iter().collect();
    faults.extend(disagreements(module, symbols));
    faults
}

/// Makes a block named `name` of the instances of `parent` whose IDs
/// are in `selection`. `parts` is what `parent` is drawn from. New IDs
/// follow from `seed`. Nothing is changed: what would be is returned.
pub fn make(
    parent: &Module,
    selection: &BTreeSet<Id>,
    name: &str,
    parts: &Parts,
    seed: &mut u64,
) -> Result<Made, String> {
    let chosen = |id: &str| selection.contains(id);
    let moved: Vec<&Instance> = parent
        .instances
        .iter()
        .filter(|instance| chosen(&instance.id))
        .collect();
    if moved.is_empty() {
        return Err("select the blocks to make a block of".into());
    }
    if moved.len() == parent.instances.len() && parent.ports.is_empty() {
        return Err(
            "that is everything in the module: there would be nothing left to hold the block"
                .into(),
        );
    }

    // For every port and net a chosen pin is on: whether something that
    // stays is on it too, and whether a chosen pin drives it or is both
    // ways.
    struct Use {
        outside: bool,
        driven_inside: bool,
        both_ways: bool,
    }
    let is_port = |id: &str| parent.ports.iter().any(|port| port.id == id);
    let mut uses: BTreeMap<&str, Use> = BTreeMap::new();
    for instance in &moved {
        let part = parts
            .part_of(instance)
            .ok_or_else(|| format!("there is no block or module named `{}`", instance.of))?;
        for (pin, signal) in &instance.conn {
            let dir = part.pins.iter().find(|(name, ..)| name == pin);
            let dir = dir.map_or(Dir::In, |(_, dir, ..)| *dir);
            let entry = uses.entry(signal.as_str()).or_insert(Use {
                outside: is_port(signal),
                driven_inside: false,
                both_ways: false,
            });
            entry.driven_inside |= dir == Dir::Out;
            entry.both_ways |= dir == Dir::InOut;
        }
    }
    for instance in parent.instances.iter().filter(|each| !chosen(&each.id)) {
        for signal in instance.conn.values() {
            if let Some(entry) = uses.get_mut(signal.as_str()) {
                entry.outside = true;
            }
        }
    }
    // A probe of the module's own on a net keeps the net outside only
    // if it stays for another reason; one on a net that goes inside is
    // moved by whoever holds the probes.
    let inside: BTreeSet<Id> = uses
        .iter()
        .filter(|(_, entry)| !entry.outside)
        .map(|(id, _)| (*id).to_owned())
        .collect();

    // The new module: the parent's parameters, so that every width and
    // value means in it what it meant; a port for each net that crosses,
    // inputs first; the chosen instances and the nets that are theirs
    // alone.
    let mut child = Module {
        name: name.to_owned(),
        note: format!("made from part of `{}`", parent.name),
        params: parent.params.clone(),
        ..Module::default()
    };
    let width_of = |id: &str| parent.signal_width(id).unwrap_or(Expr::Int(1));
    let name_of = |id: &str| {
        let port = parent.ports.iter().find(|port| port.id == id);
        let net = parent.nets.iter().find(|net| net.id == id);
        port.map(|port| port.name.clone())
            .or(net.map(|net| net.name.clone()))
            .unwrap_or_else(|| id.to_owned())
    };
    // In the order of the drawing: ports, then nets.
    let ordered: Vec<&str> = parent
        .ports
        .iter()
        .map(|port| port.id.as_str())
        .chain(parent.nets.iter().map(|net| net.id.as_str()))
        .filter(|id| uses.contains_key(id) && !inside.contains(*id))
        .collect();
    // The ID each crossing net has as a port of the new module.
    let mut port_of: BTreeMap<&str, Id> = BTreeMap::new();
    for pass in [Dir::In, Dir::InOut, Dir::Out] {
        for id in &ordered {
            let entry = &uses[id];
            let dir = match (entry.both_ways, entry.driven_inside) {
                (true, _) => Dir::InOut,
                (false, true) => Dir::Out,
                (false, false) => Dir::In,
            };
            if dir != pass {
                continue;
            }
            let taken = |id: &str| child.ports.iter().any(|port| port.id == id);
            let wanted = format!("p_{}", id.split_once('_').map_or(*id, |(_, tail)| tail));
            let port_id = match taken(&wanted) || inside.contains(&wanted) {
                false => wanted,
                true => fresh_id('p', seed, &|id| {
                    taken(id) || parent.ids().any(|each| each == id)
                }),
            };
            port_of.insert(id, port_id.clone());
            child.ports.push(Port {
                id: port_id,
                name: name_of(id),
                dir,
                width: width_of(id),
                side: Side::Auto,
                show: Default::default(),
                note: String::new(),
                start: None,
            });
        }
    }
    let inner = |signal: &str| -> Id {
        match port_of.get(signal) {
            Some(port) => port.clone(),
            None => signal.to_owned(),
        }
    };
    child.nets = parent
        .nets
        .iter()
        .filter(|net| inside.contains(&net.id))
        .cloned()
        .collect();
    child.instances = moved
        .iter()
        .map(|instance| Instance {
            conn: instance
                .conn
                .iter()
                .map(|(pin, signal)| (pin.clone(), inner(signal)))
                .collect(),
            ..(*instance).clone()
        })
        .collect();

    // Where the chosen pins are, and the box the chosen instances are
    // in.
    let pins = pin_points(parent, parts);
    let chosen_pin_at: BTreeSet<(Point, &str)> = pins
        .iter()
        .filter(|pin| {
            pin.pin
                .as_ref()
                .is_some_and(|(instance, _)| chosen(&instance.id))
        })
        .filter_map(|pin| Some((pin.at, pin.signal?)))
        .collect();
    let places: Vec<&Place> = parent
        .geometry
        .places
        .iter()
        .filter(|place| chosen(&place.of))
        .collect();
    let corners = places.iter().flat_map(|place| {
        let of = moved.iter().find(|instance| instance.id == place.of);
        let symbol = of.and_then(|instance| parts.symbol_of(instance));
        let (width, height) = symbol.map_or((4, 2), |symbol| (symbol.width, symbol.height));
        [placed(place, 0, 0), placed(place, width, height)]
    });
    let corners: Vec<Point> = corners.collect();
    let low = |pick: fn(&Point) -> i32| corners.iter().map(pick).min().unwrap_or(0);
    let high = |pick: fn(&Point) -> i32| corners.iter().map(pick).max().unwrap_or(0);
    let (left, top, right) = (low(|at| at.0), low(|at| at.1), high(|at| at.0));

    // Inside: the chosen instances where they were; the wires of the
    // nets that came whole; and of a net that crosses, the wires that
    // ran from one chosen pin to another.
    child.geometry.places = places.iter().map(|place| (*place).clone()).collect();
    let ends_chosen = |wire: &Wire| -> (bool, bool) {
        let on = |at: Option<&Point>| {
            at.is_some_and(|at| chosen_pin_at.contains(&(*at, wire.net.as_str())))
        };
        (on(wire.path.first()), on(wire.path.last()))
    };
    let mut reaching: Vec<&Wire> = Vec::new();
    let mut parent_wires: Vec<Wire> = Vec::new();
    for wire in &parent.geometry.wires {
        if inside.contains(&wire.net) {
            child.geometry.wires.push(wire.clone());
        } else if !port_of.contains_key(wire.net.as_str()) {
            parent_wires.push(wire.clone());
        } else {
            match ends_chosen(wire) {
                (true, true) => child.geometry.wires.push(Wire {
                    net: inner(&wire.net),
                    ..wire.clone()
                }),
                (false, false) => parent_wires.push(wire.clone()),
                _ => reaching.push(wire),
            }
        }
    }
    // The ports down each side of the box, and each joined to the first
    // of its pins if a plain wire can do it.
    let mut child_parts = parts.clone();
    let (mut ins, mut outs) = (0, 0);
    for number in 0..child.ports.len() {
        let port = child.ports[number].clone();
        let (x, row) = match port.dir {
            Dir::In => (left - 6, &mut ins),
            _ => (right + 6, &mut outs),
        };
        let at = (x, top + 1 + 2 * *row);
        *row += 1;
        child.geometry.places.push(Place {
            of: port.id.clone(),
            x: at.0,
            y: at.1,
            rot: 0,
        });
    }
    child.normalize();
    let child_pins: Vec<(Point, Id, bool)> = pin_points(&child, parts)
        .iter()
        .filter_map(|pin| Some((pin.at, pin.signal?.to_owned(), pin.pin.is_some())))
        .collect();
    let sound = faults(&child, parts);
    for port in child.ports.clone() {
        let at = child_pins
            .iter()
            .find(|(_, signal, pin)| *signal == port.id && !pin);
        let to = child_pins
            .iter()
            .find(|(_, signal, pin)| *signal == port.id && *pin);
        let (Some((at, ..)), Some((to, ..))) = (at, to) else {
            continue;
        };
        let taken =
            |id: &str| child.ids().any(|each| each == id) || parent.ids().any(|each| each == id);
        let id = fresh_id('w', seed, &taken);
        // By one bend, either way round: the first that touches nothing
        // it should not.
        for way in [elbow(*at, *to), elbow_other(*at, *to)] {
            let mut path = vec![*at];
            path.extend(way);
            if path.len() < 2 {
                continue;
            }
            child.geometry.wires.push(Wire {
                id: id.clone(),
                net: port.id.clone(),
                path,
                hand: false,
            });
            child.normalize();
            if faults(&child, parts).is_subset(&sound) {
                break;
            }
            child.geometry.wires.retain(|each| each.id != id);
        }
    }
    child_parts.add(&child);

    // Outside: what stays, and an instance of the new module where the
    // chosen were, or as near below as it fits.
    let mut after = parent.clone();
    after.instances.retain(|instance| !chosen(&instance.id));
    after.nets.retain(|net| !inside.contains(&net.id));
    after.geometry.places.retain(|place| !chosen(&place.of));
    after.geometry.wires = parent_wires;
    // The probes of its own on what went inside, and through what went
    // inside, are for whoever holds the probes to lead there: they are
    // left as they are here.
    let taken =
        |id: &str| parent.ids().any(|each| each == id) || child.ids().any(|each| each == id);
    let instance = fresh_id('u', seed, &taken);
    let stem = name.to_owned();
    let used = |name: &str| after.instances.iter().any(|each| each.name == name);
    let shown = match used(&stem) {
        false => stem,
        true => (1..)
            .map(|number| format!("{stem}{number}"))
            .find(|name| !used(name))
            .expect("a number is free"),
    };
    after.instances.push(Instance {
        id: instance.clone(),
        name: shown,
        of: name.to_owned(),
        // Each parameter is given the value it has here.
        params: parent
            .params
            .iter()
            .map(|param| (param.name.clone(), Expr::Name(param.name.clone())))
            .collect(),
        conn: port_of
            .iter()
            .map(|(signal, port)| {
                let port = child.ports.iter().find(|each| each.id == *port);
                (port.expect("just made").name.clone(), (*signal).to_owned())
            })
            .collect(),
        note: String::new(),
    });
    let was_wrong = faults(parent, parts);
    let lowest = parent
        .geometry
        .places
        .iter()
        .map(|place| place.y)
        .chain(
            parent
                .geometry
                .wires
                .iter()
                .flat_map(|wire| wire.path.iter().map(|at| at.1)),
        )
        .max()
        .unwrap_or(0);
    let spots = (0..12)
        .map(|step| (left, top + step * 2))
        .chain([(left, lowest + 8)]);
    let mut put = false;
    for (x, y) in spots {
        after.geometry.places.retain(|place| place.of != instance);
        after.geometry.places.push(Place {
            of: instance.clone(),
            x,
            y,
            rot: 0,
        });
        after.normalize();
        if faults(&after, &child_parts).is_subset(&was_wrong) {
            put = true;
            break;
        }
    }
    if !put {
        // Nowhere tried is free of what is drawn already: it is left
        // off the sheet for a hand to place.
        after.geometry.places.retain(|place| place.of != instance);
    }
    // A wire that reached a chosen pin is led to the pin of the new
    // instance that stands for it.
    let new_pins: Vec<(Point, Id)> = pin_points(&after, &child_parts)
        .iter()
        .filter(|pin| pin.pin.as_ref().is_some_and(|(of, _)| of.id == instance))
        .filter_map(|pin| Some((pin.at, pin.signal?.to_owned())))
        .collect();
    for wire in reaching {
        let Some((to, _)) = new_pins.iter().find(|(_, signal)| *signal == wire.net) else {
            continue;
        };
        let mut old = wire.path.clone();
        if ends_chosen(wire).0 {
            old.reverse();
        }
        // As much of the wire as can be kept, and from there to the pin
        // by one bend, either way round. The first that touches nothing
        // it should not is taken.
        'ways: for keep in (1..old.len()).rev() {
            let from = old[keep - 1];
            for way in [elbow(from, *to), elbow_other(from, *to)] {
                let mut path = old[..keep].to_vec();
                path.extend(way);
                path.dedup();
                if path.len() < 2 {
                    continue;
                }
                after.geometry.wires.push(Wire {
                    path,
                    ..wire.clone()
                });
                after.normalize();
                if faults(&after, &child_parts).is_subset(&was_wrong) {
                    break 'ways;
                }
                after.geometry.wires.retain(|each| each.id != wire.id);
            }
        }
    }
    after.normalize();
    Ok(Made {
        child,
        parent: after,
        instance,
        inside,
    })
}

/// Leads a probe to where what it was on now is, after a block was made
/// of part of the module `module`: `via` and `of` name a port or net
/// from the top, and `at` gives the module each step of the way is in.
/// Where the way goes through one of the chosen instances, or ends on a
/// net that went inside, the new instance is a step on it.
pub fn lead(
    probe: &Probe,
    modules_on_the_way: &[&str],
    module: &str,
    selection: &BTreeSet<Id>,
    made: &Made,
) -> Probe {
    let mut via = Vec::new();
    for (depth, at) in modules_on_the_way.iter().enumerate() {
        let next = probe.via.get(depth);
        let goes_in = match next {
            Some(step) => selection.contains(step),
            None => made.inside.contains(&probe.of),
        };
        if *at == module && goes_in {
            via.push(made.instance.clone());
        }
        via.extend(next.cloned());
    }
    Probe {
        via,
        ..probe.clone()
    }
}
