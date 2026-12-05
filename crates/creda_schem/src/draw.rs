//! Drawing: a module as a list of lines, rectangles, text and markers.
//!
//! A [`Scene`] is made from a module once, when the module changes. It
//! works out everything that does not depend on the view. Drawing a scene
//! through a [`View`] gives a display list in screen pixels, with what is
//! off screen left out and with less detail the further out the view is.
//!
//! The list is plain data. Whatever paints it, a canvas in the browser or
//! a test reading it, needs to know nothing about schematics. Each item
//! has a [`Style`], which the painter turns into a color and a thickness.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

use crate::geometry::{dangling_ends, on_wire, unrouted};
use crate::index::{Index, distance};
use crate::model::{Dir, Id, Module, Place, Show};
use crate::symbol::{Symbol, Symbols, pin_points};
use crate::view::{Rect, View};

/// What an item is, for the painter to choose how it looks.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style {
    /// Grid dots.
    Grid,
    /// The body of a symbol.
    Body,
    /// The name of an instance, above its symbol.
    Name,
    /// What an instance is an instance of, below its symbol.
    Kind,
    /// What a constant holds, in its body.
    Value,
    /// A pin, and a pin that must be connected and is not.
    Pin,
    PinOpen,
    PinName,
    /// A wire of one bit, and a wire of more.
    Wire,
    Bus,
    /// A connection the netlist has and no wire shows.
    Unrouted,
    /// Where wires of one net join.
    Junction,
    /// The bubble on the output of a gate that inverts.
    Bubble,
    /// A wire end that touches nothing.
    Dangling,
    /// A port shown as a switch, a button, a clock or a digit: its body.
    Control,
    /// A lamp, or what a switch or button shows, at 1; and at 0, or
    /// while not simulating.
    Lit,
    Dark,
    Port,
    PortName,
    /// Around what is selected.
    Selected,
    /// What the gesture in hand would make, and the same when it would
    /// be refused.
    Preview,
    Error,
    /// On the pin or wire the pointer would connect to.
    Hover,
    /// While simulating, wide under the wires of a net selected, so that
    /// what they carry is still seen on top.
    Joined,
    /// A one bit wire while simulating, by what it carries: 1, 0, X
    /// for unknown, Z for driven by nothing.
    One,
    Zero,
    Unknown,
    Floating,
    /// A value written beside a port or a pin while simulating.
    Live,
    /// The mark of a probe.
    Probe,
    /// A state of a state machine: its circle, filled.
    State,
    /// The state a machine is in, while it is simulated.
    Current,
    /// A state or transition a run has not been through.
    Unvisited,
    /// A transition of a state machine: its line and its arrowhead.
    Transition,
    /// The waveform: the time axis and its ticks, the name of a row,
    /// the outline of a bus that holds a value and the value in it,
    /// a stretch too busy to draw change by change, one that is all
    /// unknown, the cursor and the second marker.
    WaveAxis,
    WaveName,
    WaveBus,
    WaveText,
    WaveBusy,
    WaveUnknown,
    WaveCursor,
    WaveMarker,
}

/// What every port and net of the module carries, while simulating.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Values {
    /// By the ID of the port or net: its bits, the most significant
    /// first, each `0`, `1`, `x` or `z`.
    pub bits: HashMap<Id, String>,
    /// Of a state machine: the states and the transitions the run has
    /// been through, if that is known.
    pub visited: Option<(BTreeSet<Id>, BTreeSet<Id>)>,
}

/// Bits as they are written on the sheet: one bit as it is, more in
/// hex. A hex digit whose four bits are all unknown is `x`, all
/// undriven `z`, and one with a mix of those or of them and known bits
/// is `X`.
pub fn written(bits: &str) -> String {
    if bits.len() <= 1 {
        return bits.to_owned();
    }
    let padded = format!("{bits:0>width$}", width = bits.len().div_ceil(4) * 4);
    let digits: Vec<char> = padded.chars().collect();
    digits
        .chunks(4)
        .map(|four| {
            if four.iter().all(|bit| matches!(bit, '0' | '1')) {
                let number = four
                    .iter()
                    .fold(0, |sum, bit| sum * 2 + u32::from(*bit == '1'));
                char::from_digit(number, 16).expect("four bits are a hex digit")
            } else if four.iter().all(|bit| *bit == 'x') {
                'x'
            } else if four.iter().all(|bit| *bit == 'z') {
                'z'
            } else {
                'X'
            }
        })
        .collect()
}

impl Style {
    pub const ALL: [Style; 42] = [
        Style::Grid,
        Style::Body,
        Style::Name,
        Style::Kind,
        Style::Value,
        Style::Pin,
        Style::PinOpen,
        Style::PinName,
        Style::Wire,
        Style::Bus,
        Style::Unrouted,
        Style::Junction,
        Style::Bubble,
        Style::Dangling,
        Style::Control,
        Style::Lit,
        Style::Dark,
        Style::Port,
        Style::PortName,
        Style::Selected,
        Style::Preview,
        Style::Error,
        Style::Hover,
        Style::Joined,
        Style::One,
        Style::Zero,
        Style::Unknown,
        Style::Floating,
        Style::Live,
        Style::Probe,
        Style::WaveAxis,
        Style::WaveName,
        Style::WaveBus,
        Style::WaveText,
        Style::WaveBusy,
        Style::WaveUnknown,
        Style::WaveCursor,
        Style::WaveMarker,
        Style::State,
        Style::Transition,
        Style::Current,
        Style::Unvisited,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Style::Grid => "grid",
            Style::Body => "body",
            Style::Name => "name",
            Style::Kind => "kind",
            Style::Value => "value",
            Style::Pin => "pin",
            Style::PinOpen => "pin-open",
            Style::PinName => "pin-name",
            Style::Wire => "wire",
            Style::Bus => "bus",
            Style::Unrouted => "unrouted",
            Style::Junction => "junction",
            Style::Bubble => "bubble",
            Style::Dangling => "dangling",
            Style::Control => "control",
            Style::Lit => "lit",
            Style::Dark => "dark",
            Style::Port => "port",
            Style::PortName => "port-name",
            Style::Selected => "selected",
            Style::Preview => "preview",
            Style::Error => "error",
            Style::Hover => "hover",
            Style::Joined => "joined",
            Style::One => "one",
            Style::Zero => "zero",
            Style::Unknown => "unknown",
            Style::Floating => "floating",
            Style::Live => "live",
            Style::Probe => "probe",
            Style::State => "state",
            Style::Current => "current",
            Style::Unvisited => "unvisited",
            Style::Transition => "transition",
            Style::WaveAxis => "wave-axis",
            Style::WaveName => "wave-name",
            Style::WaveBus => "wave-bus",
            Style::WaveText => "wave-text",
            Style::WaveBusy => "wave-busy",
            Style::WaveUnknown => "wave-unknown",
            Style::WaveCursor => "wave-cursor",
            Style::WaveMarker => "wave-marker",
        }
    }
}

/// Which part of a text is at its position.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
}

/// One thing to paint. Positions and sizes are in screen pixels.
#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    /// Dots every `step` pixels across the whole screen, the first at
    /// `at`.
    Grid { at: (f64, f64), step: f64 },
    Line {
        from: (f64, f64),
        to: (f64, f64),
        style: Style,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        style: Style,
    },
    /// Text `size` pixels tall, centered vertically on `at`.
    Text {
        at: (f64, f64),
        text: String,
        size: f64,
        align: Align,
        style: Style,
    },
    /// A dot.
    Marker {
        at: (f64, f64),
        radius: f64,
        style: Style,
    },
    /// A ring, filled as its style says: a state of a state machine, or
    /// the outline of one selected.
    Circle {
        at: (f64, f64),
        radius: f64,
        style: Style,
    },
}

/// Text smaller than this many pixels is left out.
pub const SMALLEST_TEXT: f64 = 7.0;
/// Pins are left out when a grid unit is fewer pixels than this.
pub const SMALLEST_PINS: f64 = 3.0;
/// Grid dots are never closer together than this many pixels.
pub const CLOSEST_DOTS: f64 = 8.0;
/// How wide a character of a label is, for its size.
const TEXT_WIDTH: f64 = 0.6;

/// How far the body of a symbol is in from its pins, and from its top
/// and bottom, in grid units.
const STUB: f64 = 0.5;
/// The same for a tap or a joiner, whose body is narrow.
const SMALL_STUB: f64 = 1.1;
const INSET: f64 = 0.25;
/// How long the line of a port is.
const PORT: f64 = 1.0;
/// How far beyond the screen things are still drawn, in grid units, so
/// that a name reaching in from something just off screen is not lost.
const MARGIN: f64 = 8.0;

type Point = (i32, i32);

enum Thing {
    Rat {
        from: Point,
        to: Point,
    },
    Segment {
        wire: Id,
        /// Which segment of the wire it is, the first being 0.
        segment: usize,
        net: Id,
        from: Point,
        to: Point,
        bus: bool,
    },
    Instance {
        id: Id,
        place: Place,
        symbol: Symbol,
        name: String,
        kind: String,
        connected: Vec<bool>,
        /// For each pin, the port or net it is on.
        signals: Vec<Option<Id>>,
        /// What a constant holds, written in its body.
        value: Option<String>,
        /// Whether it inverts, and has a bubble on its output.
        bubble: bool,
    },
    Port {
        id: Id,
        at: Point,
        name: String,
        dir: Dir,
        /// How it is shown: as a port, or as a switch, a lamp and so on.
        show: Show,
    },
    Junction {
        at: Point,
    },
    /// The mark of a probe, on its port or on a wire of its net.
    Probe {
        at: (f64, f64),
    },
    Dangling {
        at: Point,
    },
    /// A state of a state machine: a circle about `at`, its name in it
    /// and what it sets under that.
    State {
        id: Id,
        at: (f64, f64),
        name: String,
        sets: String,
        start: bool,
        /// Its code in the register of the state.
        code: u64,
    },
    /// A transition: a curve from state to state, as the points along
    /// it, with what is written beside it.
    Transition {
        id: Id,
        points: Vec<(f64, f64)>,
        label: String,
        label_at: (f64, f64),
    },
}

/// The radius of a state, in grid units.
pub const STATE_RADIUS: f64 = 2.0;

fn float(point: Point) -> (f64, f64) {
    (f64::from(point.0), f64::from(point.1))
}

/// Where a point of a placed symbol is on the sheet. As
/// [`crate::symbol::placed`], for points between grid points.
fn turned(place: &Place, dx: f64, dy: f64) -> (f64, f64) {
    let (dx, dy) = match place.rot {
        90 => (-dy, dx),
        180 => (-dx, -dy),
        270 => (dy, -dx),
        _ => (dx, dy),
    };
    (f64::from(place.x) + dx, f64::from(place.y) + dy)
}

impl Thing {
    /// The ID it is selected by, if it can be selected.
    fn selectable(&self) -> Option<&str> {
        match self {
            Thing::Segment { wire, .. } => Some(wire),
            Thing::Instance { id, .. }
            | Thing::Port { id, .. }
            | Thing::State { id, .. }
            | Thing::Transition { id, .. } => Some(id),
            _ => None,
        }
    }

    /// The part of the sheet the thing takes up, in grid units.
    fn bounds(&self) -> Rect {
        let around =
            |points: &[(f64, f64)]| Rect::around(points.iter().copied()).expect("there are points");
        match self {
            Thing::Rat { from, to } | Thing::Segment { from, to, .. } => {
                around(&[float(*from), float(*to)])
            }
            Thing::Instance { place, symbol, .. } => {
                let (width, height) = (f64::from(symbol.width), f64::from(symbol.height));
                around(&[turned(place, 0.0, 0.0), turned(place, width, height)])
            }
            Thing::Port { at, dir, .. } => {
                let (x, y) = float(*at);
                let reach = if *dir == Dir::In {
                    -PORT - 0.5
                } else {
                    PORT + 0.5
                };
                around(&[(x, y - 0.5), (x + reach, y + 0.5)])
            }
            Thing::Junction { at } | Thing::Dangling { at } => around(&[float(*at)]).grown(0.25),
            Thing::Probe { at } => around(&[*at]).grown(0.4),
            Thing::State { at, .. } => around(&[*at]).grown(STATE_RADIUS),
            Thing::Transition { points, .. } => around(points),
        }
    }
}

/// A module made ready to draw.
pub struct Scene {
    things: Vec<Thing>,
    index: Index,
    pins: Vec<ScenePin>,
    pin_index: Index,
}

/// A pin of an instance or a port of the module, where it is on the
/// sheet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScenePin {
    pub at: (i32, i32),
    /// Such as `count.D` or `port clk`.
    pub label: String,
    /// The port or net it is connected to. A port is its own signal.
    pub signal: Option<Id>,
    /// The instance and pin name; `None` for a port.
    pub pin: Option<(Id, String)>,
}

/// Something on the sheet that can be selected, by its ID.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Target {
    Instance(Id),
    Port(Id),
    Wire(Id),
    /// A state of a state machine.
    State(Id),
    /// A transition of a state machine.
    Transition(Id),
}

impl Target {
    pub fn id(&self) -> &str {
        match self {
            Target::Instance(id)
            | Target::Port(id)
            | Target::Wire(id)
            | Target::State(id)
            | Target::Transition(id) => id,
        }
    }
}

impl Scene {
    /// The scene of a module with its own default parameters.
    pub fn new(module: &Module, symbols: &dyn Symbols) -> Scene {
        Scene::of_instance(module, symbols, &module.default_params(), &[])
    }

    /// The scene of a module as one instance of it: with the values
    /// that instance gives its parameters, which decide which of its
    /// wires are buses; and with `marks`, its ports and nets that are
    /// probed from outside, marked as its own probes are.
    pub fn of_instance(
        module: &Module,
        symbols: &dyn Symbols,
        params: &BTreeMap<String, u64>,
        marks: &[Id],
    ) -> Scene {
        let mut things = Vec::new();
        let wires = &module.geometry.wires;
        let places: HashMap<&str, &crate::model::Place> = module
            .geometry
            .places
            .iter()
            .map(|place| (place.of.as_str(), place))
            .collect();
        let place_of = |id: &str| places.get(id).copied();

        for net in unrouted(module, symbols) {
            for pair in net.anchors.windows(2) {
                things.push(Thing::Rat {
                    from: pair[0],
                    to: pair[1],
                });
            }
        }

        // A wire of more than one bit is a bus. A width that cannot be
        // worked out is drawn as one, since most are.
        let is_bus = |signal: &str| {
            let width = module
                .signal_width(signal)
                .and_then(|width| width.eval(params).ok());
            width != Some(1)
        };
        // By net: the wires of each, and whether it is a bus.
        let mut by_net: HashMap<&str, (bool, Vec<&crate::model::Wire>)> = HashMap::new();
        for wire in wires {
            let entry = by_net
                .entry(wire.net.as_str())
                .or_insert_with(|| (is_bus(&wire.net), Vec::new()));
            entry.1.push(wire);
        }
        for wire in wires {
            let bus = by_net[wire.net.as_str()].0;
            for (segment, pair) in wire.path.windows(2).enumerate() {
                things.push(Thing::Segment {
                    wire: wire.id.clone(),
                    segment,
                    net: wire.net.clone(),
                    from: pair[0],
                    to: pair[1],
                    bus,
                });
            }
        }

        for instance in &module.instances {
            let (Some(place), Some(symbol)) = (place_of(&instance.id), symbols.symbol_of(instance))
            else {
                continue;
            };
            let connected = symbol
                .pins
                .iter()
                .map(|pin| pin.optional || instance.conn.contains_key(&pin.name));
            let signals = symbol
                .pins
                .iter()
                .map(|pin| instance.conn.get(&pin.name).cloned())
                .collect();
            things.push(Thing::Instance {
                id: instance.id.clone(),
                place: place.clone(),
                connected: connected.collect(),
                signals,
                symbol,
                name: instance.name.clone(),
                kind: instance.of.clone(),
                bubble: crate::library::block(&instance.of).is_some_and(|block| block.inverts),
                value: {
                    // A parameter of the instance as a number here, or
                    // the block's default where it is not given.
                    let number = |name: &str, default: u64| match instance.params.get(name) {
                        Some(value) => value.eval(params).ok(),
                        None => Some(default),
                    };
                    let range = |high: Option<u64>, low: Option<u64>| match (high, low) {
                        (Some(high), Some(low)) if high == low => format!("[{low}]"),
                        (Some(high), Some(low)) => format!("[{high}:{low}]"),
                        _ => "[?]".to_owned(),
                    };
                    match instance.of.as_str() {
                        "const" => {
                            let value = instance.params.get("VALUE");
                            Some(value.map_or("0".to_owned(), ToString::to_string))
                        }
                        // A tap is known by the bits it takes, and a
                        // joiner by the bus it makes.
                        "slice" => {
                            let (low, width) = (number("OFFSET", 0), number("WIDTH", 1));
                            let high = low
                                .zip(width)
                                .and_then(|(low, width)| (low + width).checked_sub(1));
                            Some(range(high, low))
                        }
                        "join" => {
                            // As wide together as the inputs it has.
                            let count = number("INPUTS", 2).unwrap_or(2).clamp(2, 8) as usize;
                            let widths = &crate::library::JOIN_WIDTHS[..count];
                            let total = widths
                                .iter()
                                .map(|name| number(name, 1))
                                .try_fold(0u64, |sum, width| Some(sum + width?));
                            let top = total.and_then(|total| total.checked_sub(1));
                            Some(range(top, Some(0)))
                        }
                        _ => None,
                    }
                },
            });
        }
        for port in &module.ports {
            if let Some(place) = place_of(&port.id) {
                things.push(Thing::Port {
                    id: port.id.clone(),
                    at: (place.x, place.y),
                    name: port.name.clone(),
                    dir: port.dir,
                    show: port.show,
                });
            }
        }

        // A junction is where a wire ends on the middle or a corner of
        // another of its net, or where three or more ends meet.
        let mut junctions = BTreeSet::new();
        for wire in wires.iter().filter(|wire| wire.path.len() > 1) {
            let ends = |path: &[Point]| [path[0], path[path.len() - 1]];
            for end in ends(&wire.path) {
                let mut meeting = 1;
                let mut through = false;
                for other in by_net[wire.net.as_str()]
                    .1
                    .iter()
                    .filter(|other| other.id != wire.id)
                {
                    if other.path.len() > 1 && on_wire(end, other) {
                        match ends(&other.path).contains(&end) {
                            true => meeting += 1,
                            false => through = true,
                        }
                    }
                }
                if through || meeting >= 3 {
                    junctions.insert(end);
                }
            }
        }
        things.extend(junctions.into_iter().map(|at| Thing::Junction { at }));
        let dangling: BTreeSet<Point> = dangling_ends(module, symbols)
            .into_iter()
            .map(|end| end.at)
            .collect();
        things.extend(dangling.into_iter().map(|at| Thing::Dangling { at }));
        // A probe is marked on its port, or in the middle of the first
        // stretch of the first wire of its net.
        let own = module.probes.iter().filter(|probe| probe.is_own());
        for of in own.map(|probe| &probe.of).chain(marks) {
            let on_port = place_of(of)
                .filter(|_| module.ports.iter().any(|port| port.id == *of))
                .map(|place| float((place.x, place.y)));
            let on_wire = by_net.get(of.as_str()).and_then(|(_, wires)| {
                let path = &wires.first()?.path;
                let (a, b) = (float(*path.first()?), float(*path.get(1)?));
                Some(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0))
            });
            if let Some(at) = on_port.or(on_wire) {
                things.push(Thing::Probe { at });
            }
        }

        if let Some(fsm) = &module.fsm {
            things.extend(machine(module, fsm));
        }

        let index = Index::new(things.iter().map(Thing::bounds).collect());
        let pins: Vec<ScenePin> = pin_points(module, symbols)
            .into_iter()
            .map(|point| ScenePin {
                at: point.at,
                label: point.label,
                signal: point.signal.map(str::to_owned),
                pin: point.pin.map(|(instance, pin)| (instance.id.clone(), pin)),
            })
            .collect();
        let spot = |pin: &ScenePin| Rect::around([float(pin.at)]).expect("a point");
        let pin_index = Index::new(pins.iter().map(spot).collect());
        Scene {
            things,
            index,
            pins,
            pin_index,
        }
    }

    /// How many things there are to draw.
    pub fn len(&self) -> usize {
        self.things.len()
    }

    pub fn is_empty(&self) -> bool {
        self.things.is_empty()
    }

    /// The part of the sheet that everything is in; `None` if there is
    /// nothing.
    pub fn bounds(&self) -> Option<Rect> {
        let mut all = (0..self.things.len()).map(|number| *self.index.bounds(number));
        let first = all.next()?;
        Some(all.fold(first, |sum, each| sum.union(&each)))
    }

    /// The index of everything in the scene, and the bounds of each
    /// thing in it.
    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn pins(&self) -> &[ScenePin] {
        &self.pins
    }

    /// The pin nearest a point of the sheet and within `radius` of it,
    /// by its number in [`Scene::pins`].
    pub fn pin_near(&self, point: (f64, f64), radius: f64) -> Option<usize> {
        let far = |number: &usize| distance(point, self.pin_index.bounds(*number));
        let near = self.pin_index.near(point, radius);
        near.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The grid point of the wire nearest a point of the sheet and
    /// within `radius` of it, and the net of that wire.
    pub fn wire_near(&self, point: (f64, f64), radius: f64) -> Option<((i32, i32), &str)> {
        let mut best: Option<(f64, (i32, i32), &str)> = None;
        for number in self.index.near(point, radius) {
            if let Thing::Segment { net, .. } = &self.things[number] {
                let bounds = self.index.bounds(number);
                let far = distance(point, bounds);
                if best.as_ref().is_none_or(|(least, ..)| far < *least) {
                    // The nearest point of the segment, which has whole
                    // ends, so rounding keeps it on the segment.
                    let on = (
                        point.0.clamp(bounds.x0, bounds.x1),
                        point.1.clamp(bounds.y0, bounds.y1),
                    );
                    best = Some((far, (on.0.round() as i32, on.1.round() as i32), net));
                }
            }
        }
        best.map(|(_, at, net)| (at, net))
    }

    /// The wire segment nearest a point of the sheet and within `radius`
    /// of it: the wire, which of its segments, and the grid point of the
    /// segment nearest the point.
    pub fn segment_near(
        &self,
        point: (f64, f64),
        radius: f64,
    ) -> Option<(&str, usize, (i32, i32))> {
        let far = |number: &usize| distance(point, self.index.bounds(*number));
        let near = self.index.near(point, radius);
        let segments = near
            .iter()
            .filter(|number| matches!(self.things[**number], Thing::Segment { .. }));
        let number = segments.min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let Thing::Segment { wire, segment, .. } = &self.things[*number] else {
            return None;
        };
        let bounds = self.index.bounds(*number);
        let on = (
            point.0.clamp(bounds.x0, bounds.x1),
            point.1.clamp(bounds.y0, bounds.y1),
        );
        Some((wire, *segment, (on.0.round() as i32, on.1.round() as i32)))
    }

    /// What a press at a point of the sheet would select: the nearest
    /// wire within `radius`, or else the instance or port the point is
    /// on. Wires come first, being thin and otherwise hard to hit.
    pub fn pick(&self, point: (f64, f64), radius: f64) -> Option<Target> {
        let near = self.index.near(point, radius);
        let far = |number: &usize| distance(point, self.index.bounds(*number));
        let wire = near
            .iter()
            .filter(|number| matches!(self.things[**number], Thing::Segment { .. }))
            .min_by(|a, b| far(a).total_cmp(&far(b)));
        if let Some(Thing::Segment { wire, .. }) = wire.map(|number| &self.things[*number]) {
            return Some(Target::Wire(wire.clone()));
        }
        // A transition near its curve, the nearest; then a state the
        // point is in.
        let along = |points: &[(f64, f64)]| {
            points
                .windows(2)
                .map(|pair| to_segment(point, pair[0], pair[1]))
                .fold(f64::INFINITY, f64::min)
        };
        let transition = near
            .iter()
            .filter_map(|number| match &self.things[*number] {
                Thing::Transition { id, points, .. } => Some((along(points), id)),
                _ => None,
            })
            .filter(|(far, _)| *far <= radius)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, id)) = transition {
            return Some(Target::Transition(id.clone()));
        }
        let state = near.iter().find_map(|number| match &self.things[*number] {
            Thing::State { id, at, .. }
                if (point.0 - at.0).hypot(point.1 - at.1) <= STATE_RADIUS =>
            {
                Some(Target::State(id.clone()))
            }
            _ => None,
        });
        if state.is_some() {
            return state;
        }
        near.iter()
            .filter(|number| far(number) == 0.0)
            .find_map(|number| match &self.things[*number] {
                Thing::Instance { id, .. } => Some(Target::Instance(id.clone())),
                Thing::Port { id, .. } => Some(Target::Port(id.clone())),
                _ => None,
            })
    }

    /// Everything that can be selected, by its ID.
    pub fn ids(&self) -> BTreeSet<Id> {
        self.things
            .iter()
            .filter_map(Thing::selectable)
            .map(str::to_owned)
            .collect()
    }

    /// What a box on the sheet selects: with `touching`, everything any
    /// part of which is in it; else what is wholly in it. A wire is
    /// wholly in it when all its segments are.
    pub fn in_box(&self, rect: &Rect, touching: bool) -> BTreeSet<Id> {
        let inside = |bounds: &Rect| {
            bounds.x0 >= rect.x0
                && bounds.x1 <= rect.x1
                && bounds.y0 >= rect.y0
                && bounds.y1 <= rect.y1
        };
        // By ID: whether any part is in, and whether every part is.
        let mut seen: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
        for (number, thing) in self.things.iter().enumerate() {
            let Some(id) = thing.selectable() else {
                continue;
            };
            let bounds = self.index.bounds(number);
            let entry = seen.entry(id).or_insert((false, true));
            entry.0 |= bounds.intersects(rect);
            entry.1 &= inside(bounds);
        }
        seen.into_iter()
            .filter(|(_, (any, all))| if touching { *any } else { *all })
            .map(|(id, _)| id.to_owned())
            .collect()
    }

    /// Adds to a display list an outline of each of the things with the
    /// given IDs, moved by `shift` grid units.
    pub fn outline(
        &self,
        view: &View,
        ids: &dyn Fn(&str) -> bool,
        shift: (i32, i32),
        style: Style,
        items: &mut Vec<Item>,
    ) {
        let shift = float(shift);
        let moved = |at: (f64, f64)| view.to_screen((at.0 + shift.0, at.1 + shift.1));
        for (number, thing) in self.things.iter().enumerate() {
            match thing {
                Thing::Segment { wire, from, to, .. } if ids(wire) => {
                    items.push(Item::Line {
                        from: moved(float(*from)),
                        to: moved(float(*to)),
                        style,
                    });
                }
                Thing::State { id, at, .. } if ids(id) => {
                    items.push(Item::Circle {
                        at: moved(*at),
                        radius: (STATE_RADIUS + 0.2) * view.zoom,
                        style,
                    });
                }
                Thing::Transition { id, points, .. } if ids(id) => {
                    for pair in points.windows(2) {
                        items.push(Item::Line {
                            from: moved(pair[0]),
                            to: moved(pair[1]),
                            style,
                        });
                    }
                }
                Thing::Instance { id, .. } | Thing::Port { id, .. } if ids(id) => {
                    let bounds = self.index.bounds(number).grown(0.25);
                    let (x, y) = moved((bounds.x0, bounds.y0));
                    let (width, height) = (
                        (bounds.x1 - bounds.x0) * view.zoom,
                        (bounds.y1 - bounds.y0) * view.zoom,
                    );
                    items.push(Item::Rect {
                        x,
                        y,
                        width,
                        height,
                        style,
                    });
                }
                _ => {}
            }
        }
    }

    /// The display list for this view.
    pub fn draw(&self, view: &View) -> Vec<Item> {
        self.draw_with(view, None)
    }

    /// The display list, with what the signals carry if that is given:
    /// one bit wires in the color of their value, and the values of
    /// ports and of the buses that leave pins written beside them.
    pub fn draw_with(&self, view: &View, values: Option<&Values>) -> Vec<Item> {
        let bits_of = |signal: &str| values.and_then(|values| values.bits.get(signal));
        let level = |bits: &str| match bits {
            "1" => Style::One,
            "0" => Style::Zero,
            "z" => Style::Floating,
            _ => Style::Unknown,
        };
        let mut items = Vec::new();
        let visible = view.visible();

        // The grid: a dot on every grid point, or when those would be
        // too close, on every 8th, or every 64th.
        let mut every = 1.0;
        while every * view.zoom < CLOSEST_DOTS {
            every *= 8.0;
        }
        let first = (
            (visible.x0 / every).ceil() * every,
            (visible.y0 / every).ceil() * every,
        );
        items.push(Item::Grid {
            at: view.to_screen(first),
            step: every * view.zoom,
        });

        let zoom = view.zoom;
        let text = |items: &mut Vec<Item>,
                    at: (f64, f64),
                    text: &str,
                    size: f64,
                    align: Align,
                    style: Style| {
            if size * zoom >= SMALLEST_TEXT {
                items.push(Item::Text {
                    at: view.to_screen(at),
                    text: text.to_owned(),
                    size: size * zoom,
                    align,
                    style,
                });
            }
        };
        // A label of a symbol: drawn at its size, or when that is too
        // small to read, at the smallest that can be read, if it fits in
        // `room` grid units across.
        let label = |items: &mut Vec<Item>,
                     at: (f64, f64),
                     text: &str,
                     size: f64,
                     room: f64,
                     align: Align,
                     style: Style| {
            let mut size = size * zoom;
            if size < SMALLEST_TEXT {
                size = SMALLEST_TEXT;
                if text.chars().count() as f64 * size * TEXT_WIDTH > room * zoom {
                    return;
                }
            }
            items.push(Item::Text {
                at: view.to_screen(at),
                text: text.to_owned(),
                size,
                align,
                style,
            });
        };
        let line = |items: &mut Vec<Item>, from: (f64, f64), to: (f64, f64), style: Style| {
            items.push(Item::Line {
                from: view.to_screen(from),
                to: view.to_screen(to),
                style,
            });
        };

        for number in self.index.in_rect(&visible.grown(MARGIN)) {
            match &self.things[number] {
                Thing::Rat { from, to } => {
                    line(&mut items, float(*from), float(*to), Style::Unrouted)
                }
                Thing::Segment {
                    from, to, bus, net, ..
                } => {
                    let style = match bits_of(net) {
                        Some(bits) if bits.len() == 1 => level(bits),
                        _ if *bus => Style::Bus,
                        _ => Style::Wire,
                    };
                    line(&mut items, float(*from), float(*to), style);
                }
                Thing::Instance {
                    place,
                    symbol,
                    name,
                    kind,
                    connected,
                    signals,
                    value,
                    bubble,
                    ..
                } => {
                    let (width, height) = (f64::from(symbol.width), f64::from(symbol.height));
                    // A tap and a joiner are drawn small: a narrow body
                    // with what it does written in it, and no kind
                    // under it. A tap's two pins need no names.
                    let small = kind == "slice" || kind == "join";
                    let stub = if small { SMALL_STUB } else { STUB };
                    let body = Rect::around([
                        turned(place, stub, INSET),
                        turned(place, width - stub, height - INSET),
                    ])
                    .expect("two points");
                    // The name is above the body and the kind below it, clear
                    // of the pins if the symbol is turned so that they are
                    // on top and bottom.
                    let above = if place.rot % 180 == 0 {
                        0.5
                    } else {
                        0.5 + STUB
                    };
                    let (x, y) = view.to_screen((body.x0, body.y0));
                    items.push(Item::Rect {
                        x,
                        y,
                        width: (body.x1 - body.x0) * zoom,
                        height: (body.y1 - body.y0) * zoom,
                        style: Style::Body,
                    });
                    let across = body.x1 - body.x0;
                    label(
                        &mut items,
                        ((body.x0 + body.x1) / 2.0, body.y0 - above),
                        name,
                        0.7,
                        across + 2.0 * stub,
                        Align::Center,
                        Style::Name,
                    );
                    if !small {
                        label(
                            &mut items,
                            ((body.x0 + body.x1) / 2.0, body.y1 + above - 0.1),
                            kind,
                            0.45,
                            across + 2.0 * stub,
                            Align::Center,
                            Style::Kind,
                        );
                    }
                    if let Some(value) = value {
                        text(
                            &mut items,
                            ((body.x0 + body.x1) / 2.0, (body.y0 + body.y1) / 2.0),
                            value,
                            if small { 0.5 } else { 0.7 },
                            Align::Center,
                            Style::Value,
                        );
                    }
                    if zoom < SMALLEST_PINS {
                        continue;
                    }
                    for ((pin, connected), signal) in symbol.pins.iter().zip(connected).zip(signals)
                    {
                        let (dx, dy) = (f64::from(pin.dx), f64::from(pin.dy));
                        // Which way the body is from the pin.
                        let inward = if pin.dx == 0 { 1.0 } else { -1.0 };
                        // What a bus carries is written where it leaves
                        // the pin that drives it, above the wire.
                        let carried = signal.as_deref().and_then(bits_of);
                        if let Some(bits) =
                            carried.filter(|bits| bits.len() > 1 && pin.dir != Dir::In)
                        {
                            let align = match place.rot {
                                0 => Align::Start,
                                180 => Align::End,
                                _ => Align::Center,
                            };
                            let at = turned(place, dx - inward * 0.2, dy - 0.45);
                            text(&mut items, at, &written(bits), 0.55, align, Style::Live);
                        }
                        let style = if *connected {
                            Style::Pin
                        } else {
                            Style::PinOpen
                        };
                        line(
                            &mut items,
                            turned(place, dx, dy),
                            turned(place, dx + inward * stub, dy),
                            style,
                        );
                        // A gate that inverts has a bubble where its
                        // output leaves the body.
                        if *bubble && pin.dir != Dir::In {
                            items.push(Item::Marker {
                                at: view.to_screen(turned(place, dx + inward * stub * 0.6, dy)),
                                radius: (0.16 * zoom).max(1.5),
                                style: Style::Bubble,
                            });
                        }
                        // Of a joiner the two that come in are named,
                        // to tell them apart.
                        if kind == "slice" || (small && pin.dir != Dir::In) {
                            continue;
                        }
                        // The name is just inside the body, and reads
                        // away from the pin.
                        let align = match (place.rot, inward > 0.0) {
                            (0, true) | (180, false) => Align::Start,
                            (0, false) | (180, true) => Align::End,
                            _ => Align::Center,
                        };
                        let reach = if align == Align::Center { 0.55 } else { 0.15 };
                        // Outside a small body, along the pin's line.
                        let at = match small {
                            true => turned(place, dx + inward * 0.15, dy - 0.3),
                            false => turned(place, dx + inward * (STUB + reach), dy),
                        };
                        // Grown to be read only beside pins far enough
                        // apart for it, and across half the body, or all
                        // of it when no pin is across from it.
                        if small || align == Align::Center || zoom < SMALLEST_TEXT + 1.0 {
                            text(&mut items, at, &pin.name, 0.45, align, Style::PinName);
                        } else {
                            let across_from = symbol
                                .pins
                                .iter()
                                .any(|other| other.dy == pin.dy && other.dx != pin.dx);
                            let room = across / if across_from { 2.0 } else { 1.0 } - reach;
                            label(&mut items, at, &pin.name, 0.45, room, align, Style::PinName);
                        }
                    }
                }
                Thing::Port {
                    at,
                    name,
                    dir,
                    id,
                    show,
                } => {
                    let (x, y) = float(*at);
                    let (reach, align) = if *dir == Dir::In {
                        (-PORT, Align::End)
                    } else {
                        (PORT, Align::Start)
                    };
                    // While simulating, a port's value is above it, and a
                    // one bit port has the color of its value.
                    let carried = bits_of(id);
                    let style = match carried {
                        Some(bits) if bits.len() == 1 => level(bits),
                        _ => Style::Port,
                    };
                    line(&mut items, (x, y), (x + reach, y), style);
                    // A port shown as something to press or to look at
                    // is that, on the middle of its line; what it shows
                    // is the value, not written above.
                    let middle = (x + reach * 0.5, y);
                    let lit = match carried.map(String::as_str) {
                        Some("1") => Style::Lit,
                        Some("0") | None => Style::Dark,
                        Some(_) => Style::Unknown,
                    };
                    let rect = |items: &mut Vec<Item>, half: (f64, f64), style: Style| {
                        let corner = view.to_screen((middle.0 - half.0, middle.1 - half.1));
                        items.push(Item::Rect {
                            x: corner.0,
                            y: corner.1,
                            width: half.0 * 2.0 * zoom,
                            height: half.1 * 2.0 * zoom,
                            style,
                        });
                    };
                    let dot = |items: &mut Vec<Item>, at: (f64, f64), radius: f64, style: Style| {
                        items.push(Item::Marker {
                            at: view.to_screen(at),
                            radius: (radius * zoom).max(2.0),
                            style,
                        });
                    };
                    match show {
                        Show::Plain => {}
                        Show::Switch => {
                            // A lever, to the right when it is 1.
                            rect(&mut items, (0.45, 0.25), Style::Control);
                            let side = if lit == Style::Lit { 0.22 } else { -0.22 };
                            dot(&mut items, (middle.0 + side, y), 0.18, lit);
                        }
                        Show::Button => {
                            rect(&mut items, (0.35, 0.35), Style::Control);
                            dot(&mut items, middle, 0.22, lit);
                        }
                        Show::Clock => {
                            rect(&mut items, (0.45, 0.3), Style::Control);
                            let (left, top, bottom) = (middle.0 - 0.3, y - 0.15, y + 0.15);
                            let wave = [
                                (left, bottom),
                                (left + 0.15, bottom),
                                (left + 0.15, top),
                                (left + 0.3, top),
                                (left + 0.3, bottom),
                                (left + 0.45, bottom),
                                (left + 0.45, top),
                                (left + 0.6, top),
                            ];
                            for pair in wave.windows(2) {
                                line(&mut items, pair[0], pair[1], Style::Port);
                            }
                        }
                        Show::Lamp => dot(&mut items, middle, 0.4, lit),
                        Show::Digit => {
                            let digits = carried.map_or("-".to_owned(), |bits| written(bits));
                            let half = 0.2 + 0.2 * digits.len() as f64;
                            rect(&mut items, (half, 0.35), Style::Control);
                            text(
                                &mut items,
                                middle,
                                &digits,
                                0.55,
                                Align::Center,
                                Style::Live,
                            );
                        }
                    }
                    if let Some(bits) = carried.filter(|_| *show == Show::Plain) {
                        let at = (x + reach * 0.5, y - 0.55);
                        text(
                            &mut items,
                            at,
                            &written(bits),
                            0.55,
                            Align::Center,
                            Style::Live,
                        );
                    }
                    // Grown to be read where ports a unit apart are far
                    // enough apart for it; nothing is out beyond a port.
                    let at = (x + reach * 1.25, y);
                    if zoom < SMALLEST_TEXT + 1.0 {
                        text(&mut items, at, name, 0.7, align, Style::PortName);
                    } else {
                        let room = f64::INFINITY;
                        label(&mut items, at, name, 0.7, room, align, Style::PortName);
                    }
                }
                Thing::Junction { at } => {
                    items.push(Item::Marker {
                        at: view.to_screen(float(*at)),
                        radius: (0.15 * zoom).max(2.0),
                        style: Style::Junction,
                    });
                }
                Thing::Dangling { at } => {
                    items.push(Item::Marker {
                        at: view.to_screen(float(*at)),
                        radius: (0.2 * zoom).max(3.0),
                        style: Style::Dangling,
                    });
                }
                Thing::Probe { at } => {
                    items.push(Item::Marker {
                        at: view.to_screen(*at),
                        radius: (0.3 * zoom).max(3.0),
                        style: Style::Probe,
                    });
                }
                Thing::State {
                    id,
                    at,
                    name,
                    sets,
                    start,
                    code,
                } => {
                    // While simulating: the state it is in, lit; one the
                    // run has not been through, dashed.
                    let state = bits_of(crate::fsm::STATE)
                        .and_then(|bits| u64::from_str_radix(bits, 2).ok());
                    let unvisited = values
                        .and_then(|values| values.visited.as_ref())
                        .is_some_and(|(states, _)| !states.contains(id));
                    let style = match (state == Some(*code), unvisited) {
                        (true, _) => Style::Current,
                        (false, true) => Style::Unvisited,
                        (false, false) => Style::State,
                    };
                    items.push(Item::Circle {
                        at: view.to_screen(*at),
                        radius: STATE_RADIUS * zoom,
                        style,
                    });
                    // The start has an arrow into it from the left.
                    if *start {
                        let tip = (at.0 - STATE_RADIUS, at.1);
                        line(&mut items, (tip.0 - 1.5, tip.1), tip, Style::Transition);
                        for head in arrowhead((tip.0 - 1.5, tip.1), tip) {
                            line(&mut items, tip, head, Style::Transition);
                        }
                    }
                    let below = if sets.is_empty() { 0.0 } else { 0.35 };
                    // Smaller for a long name, to stay in the ring.
                    let size = (3.4 / (0.55 * name.chars().count().max(1) as f64)).min(0.7);
                    text(
                        &mut items,
                        (at.0, at.1 - below),
                        name,
                        size,
                        Align::Center,
                        Style::Name,
                    );
                    if !sets.is_empty() {
                        text(
                            &mut items,
                            (at.0, at.1 + 0.6),
                            sets,
                            0.45,
                            Align::Center,
                            Style::Kind,
                        );
                    }
                }
                Thing::Transition {
                    id,
                    points,
                    label,
                    label_at,
                } => {
                    let unvisited = values
                        .and_then(|values| values.visited.as_ref())
                        .is_some_and(|(_, taken)| !taken.contains(id));
                    let style = match unvisited {
                        true => Style::Unvisited,
                        false => Style::Transition,
                    };
                    for pair in points.windows(2) {
                        line(&mut items, pair[0], pair[1], style);
                    }
                    if let [.., before, tip] = points.as_slice() {
                        for head in arrowhead(*before, *tip) {
                            line(&mut items, *tip, head, style);
                        }
                    }
                    if !label.is_empty() {
                        text(
                            &mut items,
                            *label_at,
                            label,
                            0.5,
                            Align::Center,
                            Style::PinName,
                        );
                    }
                }
            }
        }
        items
    }
}

/// A display list as text, an item to a line, for tests and for looking
/// at. Numbers are to a hundredth of a pixel.
pub fn dump(items: &[Item]) -> String {
    fn number(value: f64) -> String {
        let rounded = (value * 100.0).round() / 100.0;
        if rounded == 0.0 {
            "0".to_owned()
        } else {
            rounded.to_string()
        }
    }
    let point = |at: &(f64, f64)| format!("{},{}", number(at.0), number(at.1));
    let mut text = String::new();
    for item in items {
        let _ = match item {
            Item::Grid { at, step } => writeln!(text, "grid {} every {}", point(at), number(*step)),
            Item::Line { from, to, style } => {
                writeln!(text, "line {} {} {}", style.name(), point(from), point(to))
            }
            Item::Rect {
                x,
                y,
                width,
                height,
                style,
            } => {
                writeln!(
                    text,
                    "rect {} {} {}x{}",
                    style.name(),
                    point(&(*x, *y)),
                    number(*width),
                    number(*height)
                )
            }
            Item::Text {
                at,
                text: words,
                size,
                align,
                style,
            } => {
                let align = match align {
                    Align::Start => "start",
                    Align::Center => "center",
                    Align::End => "end",
                };
                writeln!(
                    text,
                    "text {} {} {align} {} {words:?}",
                    style.name(),
                    point(at),
                    number(*size)
                )
            }
            Item::Marker { at, radius, style } => writeln!(
                text,
                "marker {} {} r{}",
                style.name(),
                point(at),
                number(*radius)
            ),
            Item::Circle { at, radius, style } => writeln!(
                text,
                "circle {} {} r{}",
                style.name(),
                point(at),
                number(*radius)
            ),
        };
    }
    text
}

/// How far a point is from a segment.
fn to_segment(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = match length > 0.0 {
        true => (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / length).clamp(0.0, 1.0),
        false => 0.0,
    };
    (point.0 - (a.0 + t * dx)).hypot(point.1 - (a.1 + t * dy))
}

/// The two back ends of an arrowhead at `tip`, coming from `from`.
fn arrowhead(from: (f64, f64), tip: (f64, f64)) -> [(f64, f64); 2] {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let length = dx.hypot(dy).max(1e-9);
    let (ux, uy) = (dx / length, dy / length);
    let (back, side) = (0.6, 0.3);
    [
        (tip.0 - ux * back - uy * side, tip.1 - uy * back + ux * side),
        (tip.0 - ux * back + uy * side, tip.1 - uy * back - ux * side),
    ]
}

/// What a state machine draws: its states, and its transitions as
/// curves. Between two states a transition is straight, unless there
/// are others between them, when each bows out to a side of its own; one
/// from a state to itself is a loop above it.
fn machine(module: &Module, fsm: &crate::fsm::Fsm) -> Vec<Thing> {
    let name_of = |id: &str| -> String {
        module
            .ports
            .iter()
            .find(|port| port.id == id)
            .map_or(id.to_owned(), |port| port.name.clone())
    };
    let sets = |set: &BTreeMap<Id, String>| -> String {
        let parts: Vec<String> = set
            .iter()
            .map(|(id, value)| format!("{}={value}", name_of(id)))
            .collect();
        parts.join(" ")
    };
    let mut things = Vec::new();
    let center = |id: &str| {
        fsm.state(id)
            .map(|state| (f64::from(state.x), f64::from(state.y)))
    };
    let codes = crate::lower_fsm::codes(fsm).1;
    for (state, code) in fsm.states.iter().zip(codes) {
        things.push(Thing::State {
            id: state.id.clone(),
            at: (f64::from(state.x), f64::from(state.y)),
            name: state.name.clone(),
            sets: sets(&state.outputs),
            start: state.id == fsm.start,
            code,
        });
    }
    // Which of those between the same two states, either way, each is.
    let mut between: BTreeMap<(Id, Id), Vec<&crate::fsm::Transition>> = BTreeMap::new();
    for transition in &fsm.transitions {
        let key = match transition.from <= transition.to {
            true => (transition.from.clone(), transition.to.clone()),
            false => (transition.to.clone(), transition.from.clone()),
        };
        between.entry(key).or_default().push(transition);
    }
    for transition in &fsm.transitions {
        let (Some(from), Some(to)) = (center(&transition.from), center(&transition.to)) else {
            continue;
        };
        let out: Vec<&crate::fsm::Transition> = fsm.out_of(&transition.from).collect();
        let order = out
            .iter()
            .position(|each| each.id == transition.id)
            .unwrap_or(0);
        let mut label = match out.len() > 1 {
            true => format!("{}: ", order + 1),
            false => String::new(),
        };
        label.push_str(match transition.when.trim() {
            "" if out.len() > 1 => "always",
            "" => "",
            when => when,
        });
        let set = sets(&transition.outputs);
        if !set.is_empty() {
            label = format!("{label} / {set}").trim().to_owned();
        }
        let key = match transition.from <= transition.to {
            true => (transition.from.clone(), transition.to.clone()),
            false => (transition.to.clone(), transition.from.clone()),
        };
        let group = &between[&key];
        let which = group
            .iter()
            .position(|each| each.id == transition.id)
            .unwrap_or(0);
        let (start, control, end) = if transition.from == transition.to {
            // A loop above, each further out.
            let reach = STATE_RADIUS * 2.6 + 1.6 * which as f64;
            let side = STATE_RADIUS * 0.7;
            (
                (from.0 - side, from.1 - side),
                (from.0, from.1 - reach - STATE_RADIUS),
                (from.0 + side, from.1 - side),
            )
        } else {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let length = dx.hypot(dy).max(1e-9);
            // Bowed to the left of the way it goes, from the line from
            // the first state of the two to the second: alone it is
            // straight; with others, each further out on its side.
            let alone = group.len() == 1;
            let bow = if alone {
                0.0
            } else {
                1.4 * (which / 2 + 1) as f64
            };
            let normal = (-dy / length, dx / length);
            let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            let control = (
                middle.0 + normal.0 * bow * 2.0,
                middle.1 + normal.1 * bow * 2.0,
            );
            let edge = |at: (f64, f64), toward: (f64, f64)| {
                let (x, y) = (toward.0 - at.0, toward.1 - at.1);
                let length = x.hypot(y).max(1e-9);
                (
                    at.0 + x / length * STATE_RADIUS,
                    at.1 + y / length * STATE_RADIUS,
                )
            };
            (edge(from, control), control, edge(to, control))
        };
        let points: Vec<(f64, f64)> = (0..=16)
            .map(|step| {
                let t = f64::from(step) / 16.0;
                let u = 1.0 - t;
                (
                    u * u * start.0 + 2.0 * u * t * control.0 + t * t * end.0,
                    u * u * start.1 + 2.0 * u * t * control.1 + t * t * end.1,
                )
            })
            .collect();
        // A third of the way from where it leaves: so that the labels of
        // two that cross in the middle are apart.
        let near_start = points[5];
        let label_at = (near_start.0, near_start.1 - 0.5);
        things.push(Thing::Transition {
            id: transition.id.clone(),
            points,
            label,
            label_at,
        });
    }
    things
}
