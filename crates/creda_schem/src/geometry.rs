//! What the drawing says, and whether it agrees with the netlist.
//!
//! The netlist is the truth about what is connected. The drawing must
//! never show a connection the netlist does not have:
//!
//! - where a wire passes over a pin, or has a corner or an end on it,
//!   that pin is connected to the wire's net;
//! - where a wire ends on another wire, both are of the same net;
//! - two pins on the same spot are connected to the same net;
//! - wires of two nets never run along each other, one on top of the
//!   other, where they could not be told apart.
//!
//! Wires crossing in the middle of both are not connected, whatever
//! their nets. A connection the netlist has and no wire shows is allowed,
//! and listed as unrouted, like a rat's nest line on a circuit board.

use std::collections::BTreeMap;

use crate::model::{Module, Wire};
use crate::symbol::{PinPoint, Symbols, pin_points};

type Point = (i32, i32);

/// True if `point` is on the segment from `a` to `b`, ends included.
fn on_segment(point: Point, a: Point, b: Point) -> bool {
    let between =
        |value: i32, low: i32, high: i32| value >= low.min(high) && value <= low.max(high);
    (a.0 == b.0 && point.0 == a.0 && between(point.1, a.1, b.1))
        || (a.1 == b.1 && point.1 == a.1 && between(point.0, a.0, b.0))
}

/// True if `point` is anywhere on the wire.
pub fn on_wire(point: Point, wire: &Wire) -> bool {
    wire.path
        .windows(2)
        .any(|pair| on_segment(point, pair[0], pair[1]))
}

/// Where two segments run along each other for more than a point, if
/// they do: the two ends of the shared part.
fn shared(a: (Point, Point), b: (Point, Point)) -> Option<(Point, Point)> {
    let span = |low_a: i32, high_a: i32, low_b: i32, high_b: i32| {
        let low = low_a.min(high_a).max(low_b.min(high_b));
        let high = low_a.max(high_a).min(low_b.max(high_b));
        (low < high).then_some((low, high))
    };
    let ((a0, a1), (b0, b1)) = (a, b);
    if a0.1 == a1.1 && b0.1 == b1.1 && a0.1 == b0.1 {
        let (low, high) = span(a0.0, a1.0, b0.0, b1.0)?;
        Some(((low, a0.1), (high, a0.1)))
    } else if a0.0 == a1.0 && b0.0 == b1.0 && a0.0 == b0.0 {
        let (low, high) = span(a0.1, a1.1, b0.1, b1.1)?;
        Some(((a0.0, low), (a0.0, high)))
    } else {
        None
    }
}

/// Where a path would run along a wire of a net that is not `ours`, if
/// it would: the wire, and the two ends of the shared part.
pub fn runs_along<'a>(
    module: &'a Module,
    path: &[Point],
    ours: &dyn Fn(&str) -> bool,
) -> Option<(&'a Wire, Point, Point)> {
    for wire in module.geometry.wires.iter().filter(|wire| !ours(&wire.net)) {
        for mine in path.windows(2) {
            for theirs in wire.path.windows(2) {
                if let Some((from, to)) = shared((mine[0], mine[1]), (theirs[0], theirs[1])) {
                    return Some((wire, from, to));
                }
            }
        }
    }
    None
}

/// The two ends of a wire.
fn ends(wire: &Wire) -> impl Iterator<Item = Point> + '_ {
    wire.path
        .first()
        .into_iter()
        .chain(wire.path.last().filter(|_| wire.path.len() > 1))
        .copied()
}

/// Where the drawing shows a connection the netlist does not have, as
/// sentences. An empty list means the two agree.
pub fn disagreements(module: &Module, symbols: &dyn Symbols) -> Vec<String> {
    let pins = pin_points(module, symbols);
    let wires = &module.geometry.wires;
    let name = |signal: &str| {
        let port = module
            .ports
            .iter()
            .find(|port| port.id == signal)
            .map(|port| port.name.as_str());
        let net = module
            .nets
            .iter()
            .find(|net| net.id == signal)
            .map(|net| net.name.as_str());
        port.or(net).unwrap_or(signal).to_owned()
    };
    let mut problems = Vec::new();

    for wire in wires {
        {
            for pin in pins.iter().filter(|pin| on_wire(pin.at, wire)) {
                let corner = pin.at;
                if pin.signal != Some(wire.net.as_str()) {
                    let on = match pin.signal {
                        Some(signal) => format!("is connected to `{}`", name(signal)),
                        None => "is not connected".into(),
                    };
                    problems.push(format!(
                        "a wire of `{}` reaches {} at ({}, {}), which {on}",
                        name(&wire.net),
                        pin.label,
                        corner.0,
                        corner.1
                    ));
                }
            }
        }
        for end in ends(wire) {
            for other in wires
                .iter()
                .filter(|other| other.id != wire.id && other.net != wire.net)
            {
                if on_wire(end, other) {
                    problems.push(format!(
                        "a wire of `{}` ends on a wire of `{}` at ({}, {})",
                        name(&wire.net),
                        name(&other.net),
                        end.0,
                        end.1
                    ));
                }
            }
        }
    }
    for (index, wire) in wires.iter().enumerate() {
        for other in wires[index + 1..]
            .iter()
            .filter(|other| other.net != wire.net)
        {
            let along = wire.path.windows(2).find_map(|ours| {
                let theirs = &mut other.path.windows(2);
                theirs.find_map(|theirs| shared((ours[0], ours[1]), (theirs[0], theirs[1])))
            });
            if let Some((from, to)) = along {
                problems.push(format!(
                    "a wire of `{}` runs along a wire of `{}` from ({}, {}) to ({}, {})",
                    name(&wire.net),
                    name(&other.net),
                    from.0,
                    from.1,
                    to.0,
                    to.1
                ));
            }
        }
    }
    for (index, pin) in pins.iter().enumerate() {
        for other in pins[index + 1..].iter().filter(|other| other.at == pin.at) {
            if pin.signal.is_none() || pin.signal != other.signal {
                problems.push(format!(
                    "{} and {} are on the same spot, ({}, {}), and are not connected to each other",
                    pin.label, other.label, pin.at.0, pin.at.1
                ));
            }
        }
    }
    problems
}

/// A wire end that touches nothing of its net: no pin and no other wire.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Dangling {
    pub wire: String,
    pub at: Point,
}

pub fn dangling_ends(module: &Module, symbols: &dyn Symbols) -> Vec<Dangling> {
    let pins = pin_points(module, symbols);
    let wires = &module.geometry.wires;
    let mut dangling = Vec::new();
    for wire in wires {
        for end in ends(wire) {
            let on_pin = pins
                .iter()
                .any(|pin| pin.at == end && pin.signal == Some(wire.net.as_str()));
            let on_other = wires
                .iter()
                .any(|other| other.id != wire.id && other.net == wire.net && on_wire(end, other));
            if !on_pin && !on_other {
                dangling.push(Dangling {
                    wire: wire.id.clone(),
                    at: end,
                });
            }
        }
    }
    dangling
}

/// A net whose pins the drawing does not join into one piece.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unrouted {
    /// The ID of the port or net.
    pub signal: String,
    /// The pins, by label, in the pieces the drawing makes of them. More
    /// than one piece means something is left to draw.
    pub islands: Vec<Vec<String>>,
    /// Where one pin of each piece is, for drawing a line between them.
    pub anchors: Vec<Point>,
}

/// Every net with pins that no wire joins, with the pieces it is in.
pub fn unrouted(module: &Module, symbols: &dyn Symbols) -> Vec<Unrouted> {
    let pins = pin_points(module, symbols);
    let mut by_signal: BTreeMap<&str, Vec<&PinPoint>> = BTreeMap::new();
    for pin in &pins {
        if let Some(signal) = pin.signal {
            by_signal.entry(signal).or_default().push(pin);
        }
    }
    let mut result = Vec::new();
    for (signal, pins) in by_signal {
        let wires: Vec<&Wire> = module
            .geometry
            .wires
            .iter()
            .filter(|wire| wire.net == signal)
            .collect();
        // Pins first, then wires; joined where they touch.
        let mut group: Vec<usize> = (0..pins.len() + wires.len()).collect();
        fn find(group: &mut [usize], mut node: usize) -> usize {
            while group[node] != node {
                group[node] = group[group[node]];
                node = group[node];
            }
            node
        }
        let join = |a: usize, b: usize, group: &mut Vec<usize>| {
            let (a, b) = (find(group, a), find(group, b));
            group[a.max(b)] = a.min(b);
        };
        for (w, wire) in wires.iter().enumerate() {
            for (p, pin) in pins.iter().enumerate() {
                if on_wire(pin.at, wire) {
                    join(p, pins.len() + w, &mut group);
                }
            }
            for (v, other) in wires.iter().enumerate().skip(w + 1) {
                let touch = ends(wire).any(|end| on_wire(end, other))
                    || ends(other).any(|end| on_wire(end, wire));
                if touch {
                    join(pins.len() + w, pins.len() + v, &mut group);
                }
            }
        }
        // Two pins on one spot are joined without a wire.
        for (p, pin) in pins.iter().enumerate() {
            for (q, other) in pins.iter().enumerate().skip(p + 1) {
                if pin.at == other.at {
                    join(p, q, &mut group);
                }
            }
        }
        let mut islands: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut anchors: BTreeMap<usize, Point> = BTreeMap::new();
        for (p, pin) in pins.iter().enumerate() {
            let island = find(&mut group, p);
            islands.entry(island).or_default().push(pin.label.clone());
            anchors.entry(island).or_insert(pin.at);
        }
        if islands.len() > 1 {
            result.push(Unrouted {
                signal: signal.to_owned(),
                islands: islands.into_values().collect(),
                anchors: anchors.into_values().collect(),
            });
        }
    }
    result
}
