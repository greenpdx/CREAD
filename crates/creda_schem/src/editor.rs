//! The editor: what the pointer and keys do to a module.
//!
//! It is a state machine. It is told what happened, in screen pixels: a
//! button went down, the pointer moved, a key was pressed. It answers
//! with a display list and a short account of itself. It knows no
//! browser, so a test can play a gesture and look at the result.
//!
//! Everything it changes, it changes through [`Document`], in groups of
//! commands. So every gesture can be undone as one step, and a gesture
//! that would leave the drawing showing what the netlist does not have
//! is refused, with the reason in [`Editor::message`].
//!
//! Distances that matter to the hand, how near is near enough to snap to
//! a pin or to pick a wire, are in screen pixels. They do not shrink as
//! the view zooms out.

use std::collections::{BTreeMap, BTreeSet};

use crate::draw::{Item, Scene, Style};
use crate::edit::{Command, Document};
use crate::expr::Expr;
use crate::geometry::runs_along;
use crate::library;
use crate::model::{Id, Instance, Module, Net, Wire, fresh_id};
use crate::reshape;
use crate::symbol::{LibrarySymbols, Symbols, pin_points, placed};
use crate::view::View;

/// How near the pointer must be to a pin or a wire to snap to it, and to
/// a wire to pick it, in screen pixels.
pub const SNAP: f64 = 12.0;
pub const PICK: f64 = 6.0;
/// How far the pointer must move with the button down before a press is
/// a drag, in screen pixels.
pub const DRAG: f64 = 4.0;

type Point = (i32, i32);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Press to select, drag what is selected to move it.
    Select,
    /// Press on a pin or a wire, then on corners, then on a pin or wire.
    Wire,
    /// Press to put down an instance of this block.
    Place(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// What a point of the sheet is on, for a wire that starts or ends there.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Anchor {
    /// The port or net already there.
    net: Option<Id>,
    /// The unconnected pin there: its instance and name.
    open: Option<(Id, String)>,
    /// Whether it is a pin or a wire at all, and not just a grid point.
    on_something: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum State {
    Idle,
    /// The button is down on something selected and has not moved far.
    /// If it is on a wire, which wire and segment.
    Pressed {
        at: (f64, f64),
        segment: Option<(Id, usize)>,
    },
    /// A segment of a wire is being dragged sideways.
    Reshaping {
        wire: Id,
        segment: usize,
        from: (f64, f64),
        by: Point,
    },
    /// What is selected is being dragged, by this many grid units so far.
    Moving {
        from: (f64, f64),
        by: Point,
    },
    /// A wire is being drawn. `points` are its corners so far, the first
    /// its start. `pressed` is where the button went down to start it,
    /// until the button comes up.
    Wiring {
        points: Vec<Point>,
        start: Anchor,
        pressed: Option<(f64, f64)>,
    },
}

/// A short account of the editor, for the page around the canvas.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Status {
    /// `select`, `wire`, or the name of the block being placed.
    pub tool: String,
    /// The IDs of what is selected.
    pub selection: Vec<Id>,
    /// The pin the pointer would connect to, such as `count.D`.
    pub hover: Option<String>,
    /// Why the last gesture was refused.
    pub message: Option<String>,
    pub wiring: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

pub struct Editor {
    document: Document,
    scene: Scene,
    view: View,
    tool: Tool,
    selection: BTreeSet<Id>,
    state: State,
    /// Where the pointer was when the view began to be dragged.
    panning: Option<(f64, f64)>,
    pointer: (f64, f64),
    /// The rotation the next placed instance will have.
    turn: u16,
    message: Option<String>,
    seed: u64,
}

/// The corners of a path from one point to another along the grid: the
/// longer way first.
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

impl Editor {
    /// Starts editing a module, which must be sound, in a view that
    /// shows all of it. New IDs follow from `seed`.
    pub fn new(module: Module, width: f64, height: f64, seed: u64) -> Result<Editor, String> {
        let document = Document::new(module, &LibrarySymbols)?;
        let scene = Scene::new(document.module(), &LibrarySymbols);
        let mut editor = Editor {
            document,
            scene,
            view: View::new(width, height),
            tool: Tool::Select,
            selection: BTreeSet::new(),
            state: State::Idle,
            panning: None,
            pointer: (0.0, 0.0),
            turn: 0,
            message: None,
            seed,
        };
        editor.fit();
        Ok(editor)
    }

    pub fn module(&self) -> &Module {
        self.document.module()
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }

    pub fn tool(&self) -> &Tool {
        &self.tool
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn selection(&self) -> impl Iterator<Item = &str> {
        self.selection.iter().map(String::as_str)
    }

    /// Changes tool, giving up any gesture in hand.
    pub fn set_tool(&mut self, tool: Tool) {
        self.state = State::Idle;
        self.message = None;
        if tool != Tool::Select {
            self.selection.clear();
        }
        self.turn = 0;
        self.tool = tool;
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        self.view.size = (width, height);
    }

    /// Shows everything.
    pub fn fit(&mut self) {
        if let Some(bounds) = self.scene.bounds() {
            self.view.fit(bounds);
        }
    }

    /// The wheel: zooms about the pointer.
    pub fn wheel(&mut self, x: f64, y: f64, factor: f64) {
        self.view.zoom_at((x, y), factor);
    }

    // ---- what is under the pointer ----

    /// The nearest grid point to a screen point.
    fn grid(&self, at: (f64, f64)) -> Point {
        let (x, y) = self.view.to_sheet(at);
        (x.round() as i32, y.round() as i32)
    }

    /// Where a wire would start or end for a screen point: on the
    /// nearest pin within reach, or else the nearest wire, or else the
    /// nearest grid point. With the point comes the number of the pin.
    fn snap(&self, at: (f64, f64)) -> (Point, Anchor, Option<usize>) {
        let sheet = self.view.to_sheet(at);
        let reach = SNAP / self.view.zoom;
        if let Some(number) = self.scene.pin_near(sheet, reach) {
            let pin = &self.scene.pins()[number];
            let open = if pin.signal.is_none() {
                pin.pin.clone()
            } else {
                None
            };
            return (
                pin.at,
                Anchor {
                    net: pin.signal.clone(),
                    open,
                    on_something: true,
                },
                Some(number),
            );
        }
        if let Some((point, net)) = self.scene.wire_near(sheet, reach) {
            return (
                point,
                Anchor {
                    net: Some(net.to_owned()),
                    open: None,
                    on_something: true,
                },
                None,
            );
        }
        // The nearest grid point, and whatever is exactly on it: close
        // in, a grid unit is more pixels than the reach.
        let point = self.grid(at);
        let exact = (f64::from(point.0), f64::from(point.1));
        if let Some(number) = self.scene.pin_near(exact, 0.0) {
            let pin = &self.scene.pins()[number];
            let open = if pin.signal.is_none() {
                pin.pin.clone()
            } else {
                None
            };
            return (
                pin.at,
                Anchor {
                    net: pin.signal.clone(),
                    open,
                    on_something: true,
                },
                Some(number),
            );
        }
        if let Some((point, net)) = self.scene.wire_near(exact, 0.0) {
            return (
                point,
                Anchor {
                    net: Some(net.to_owned()),
                    open: None,
                    on_something: true,
                },
                None,
            );
        }
        (
            point,
            Anchor {
                net: None,
                open: None,
                on_something: false,
            },
            None,
        )
    }

    /// Where the instance being placed would go: so that the pointer is
    /// on the middle of its first pin row.
    fn place_at(&self) -> (i32, i32, u16) {
        let pointer = self.grid(self.pointer);
        let unturned = crate::model::Place {
            of: String::new(),
            x: 0,
            y: 0,
            rot: self.turn,
        };
        let (dx, dy) = placed(&unturned, 2, 1);
        (pointer.0 - dx, pointer.1 - dy, self.turn)
    }

    // ---- changing the module ----

    /// Applies a group of commands as one step. If it is refused, says
    /// why in the message and returns false.
    fn apply(&mut self, group: &[Command]) -> bool {
        match self.document.apply(group, &LibrarySymbols) {
            Ok(()) => {
                self.changed();
                true
            }
            Err(reason) => {
                self.message = Some(reason);
                false
            }
        }
    }

    /// After the module has changed: draws it again, and forgets
    /// anything selected that is no longer there.
    fn changed(&mut self) {
        self.scene = Scene::new(self.document.module(), &LibrarySymbols);
        let module = self.document.module();
        let known: BTreeSet<&str> = module.ids().collect();
        self.selection.retain(|id| known.contains(id.as_str()));
    }

    pub fn undo(&mut self) -> bool {
        self.state = State::Idle;
        let done = self.document.undo();
        self.changed();
        done
    }

    pub fn redo(&mut self) -> bool {
        self.state = State::Idle;
        let done = self.document.redo();
        self.changed();
        done
    }

    fn new_id(&mut self, kind: char, also: &[Id]) -> Id {
        let module = self.document.module();
        let taken =
            |id: &str| module.ids().any(|each| each == id) || also.iter().any(|each| each == id);
        fresh_id(kind, &mut self.seed, &taken)
    }

    /// A name that nothing in `taken` has: `stem` and the first number
    /// that makes it new.
    fn new_name<'a>(stem: &str, taken: impl Iterator<Item = &'a str>) -> String {
        let taken: BTreeSet<&str> = taken.collect();
        (1..)
            .map(|number| format!("{stem}{number}"))
            .find(|name| !taken.contains(name.as_str()))
            .expect("a number is free")
    }

    /// Puts down an instance of a block where the pointer is.
    fn place(&mut self, block: &str) {
        if LibrarySymbols.symbol(block).is_none() {
            self.message = Some(format!("there is no block `{block}`"));
            return;
        }
        let id = self.new_id('u', &[]);
        let name = Self::new_name(
            block,
            self.module()
                .instances
                .iter()
                .map(|instance| instance.name.as_str()),
        );
        let instance = Instance {
            id: id.clone(),
            name,
            of: block.to_owned(),
            params: BTreeMap::new(),
            conn: BTreeMap::new(),
            note: String::new(),
        };
        let place = Some(self.place_at());
        self.apply(&[
            Command::AddInstance { instance },
            Command::SetPlace { of: id, place },
        ]);
    }

    /// The commands that put the selected instances and ports where
    /// `to` says, move the selected wires by `by`, and take with them the
    /// ends of the other wires that are on their pins. With `follow`
    /// false those wires are left where they are.
    fn relocate(
        &self,
        to: &dyn Fn(&crate::model::Place) -> (i32, i32, u16),
        by: Point,
        follow: bool,
    ) -> Vec<Command> {
        let module = self.document.module();
        let mut group = Vec::new();
        for place in module
            .geometry
            .places
            .iter()
            .filter(|place| self.selection.contains(&place.of))
        {
            let new = to(place);
            if new != (place.x, place.y, place.rot) {
                group.push(Command::SetPlace {
                    of: place.of.clone(),
                    place: Some(new),
                });
            }
        }
        if !follow || group.is_empty() {
            self.shift_wires(by, &mut group);
            return group;
        }
        // Where each pin is before and after.
        let mut after = module.clone();
        for command in &group {
            let _ = after.apply(command);
        }
        let (old, new) = (
            pin_points(module, &LibrarySymbols),
            pin_points(&after, &LibrarySymbols),
        );
        let moves: Vec<(Point, Point, &str)> = old
            .iter()
            .zip(&new)
            .filter(|(old, new)| old.at != new.at)
            .filter_map(|(old, new)| Some((old.at, new.at, old.signal?)))
            .collect();
        self.shift_wires(by, &mut group);
        for wire in module
            .geometry
            .wires
            .iter()
            .filter(|wire| !self.selection.contains(&wire.id) && wire.path.len() > 1)
        {
            let target = |end: Point| {
                moves
                    .iter()
                    .find(|(from, _, signal)| *from == end && *signal == wire.net)
                    .map(|(_, to, _)| *to)
            };
            let (first, last) = (wire.path[0], wire.path[wire.path.len() - 1]);
            let (first_to, last_to) = (target(first), target(last));
            // Corners that must stay: where pins of the net will be.
            let fixed = |point: Point| {
                new.iter()
                    .any(|pin| pin.at == point && pin.signal == Some(wire.net.as_str()))
            };
            let path = match (first_to, last_to) {
                (None, None) => continue,
                // Both ends go the same way: the whole wire goes.
                (Some(a), Some(b))
                    if (a.0 - first.0, a.1 - first.1) == (b.0 - last.0, b.1 - last.1) =>
                {
                    wire.path
                        .iter()
                        .map(|point| (point.0 + a.0 - first.0, point.1 + a.1 - first.1))
                        .collect()
                }
                _ => {
                    let mut path = wire.path.clone();
                    if let Some(to) = first_to {
                        path = reshape::move_end(&path, true, to, &fixed);
                    }
                    if let (Some(to), true) = (last_to, path.len() > 1) {
                        path = reshape::move_end(&path, false, to, &fixed);
                    }
                    path
                }
            };
            group.push(match path.len() {
                0 | 1 => Command::RemoveWire {
                    id: wire.id.clone(),
                },
                _ => Command::SetPath {
                    id: wire.id.clone(),
                    path,
                    hand: wire.hand,
                },
            });
        }
        group
    }

    /// Adds the commands that move each selected wire by `by`.
    fn shift_wires(&self, by: Point, group: &mut Vec<Command>) {
        if by == (0, 0) {
            return;
        }
        let wires = &self.document.module().geometry.wires;
        for wire in wires
            .iter()
            .filter(|wire| self.selection.contains(&wire.id))
        {
            let path = wire
                .path
                .iter()
                .map(|point| (point.0 + by.0, point.1 + by.1))
                .collect();
            group.push(Command::SetPath {
                id: wire.id.clone(),
                path,
                hand: wire.hand,
            });
        }
    }

    /// Moves or turns what is selected, taking wires along. If the wires
    /// cannot follow, they are left behind with loose ends, and the
    /// message says why.
    fn relocate_selection(
        &mut self,
        to: &dyn Fn(&crate::model::Place) -> (i32, i32, u16),
        by: Point,
    ) {
        let group = self.relocate(to, by, true);
        if self.apply(&group) {
            return;
        }
        let plain = self.relocate(to, by, false);
        if plain == group {
            return;
        }
        let reason = self.message.take().unwrap_or_default();
        if self.apply(&plain) {
            self.message = Some(format!("the wires were left behind: {reason}"));
        }
    }

    /// Moves everything selected by a number of grid units.
    fn move_selection(&mut self, by: Point) {
        self.relocate_selection(&|place| (place.x + by.0, place.y + by.1, place.rot), by);
    }

    /// Turns each selected instance a quarter turn.
    fn turn_selection(&mut self) {
        // About the middle of the symbol, so that it turns where it is.
        let module = self.document.module();
        let turn = |place: &crate::model::Place| {
            let of = module
                .instances
                .iter()
                .find(|instance| instance.id == place.of)
                .map(|instance| instance.of.as_str());
            let symbol = of.and_then(|of| LibrarySymbols.symbol(of))?;
            let turned = crate::model::Place {
                rot: (place.rot + 90) % 360,
                ..place.clone()
            };
            let middle = (symbol.width / 2, symbol.height / 2);
            let (was, is) = (
                placed(place, middle.0, middle.1),
                placed(&turned, middle.0, middle.1),
            );
            Some((
                place.of.clone(),
                (place.x + was.0 - is.0, place.y + was.1 - is.1, turned.rot),
            ))
        };
        let turned: BTreeMap<Id, (i32, i32, u16)> =
            module.geometry.places.iter().filter_map(turn).collect();
        let to = |place: &crate::model::Place| {
            turned
                .get(&place.of)
                .copied()
                .unwrap_or((place.x, place.y, place.rot))
        };
        self.relocate_selection(&to, (0, 0));
    }

    /// Which points of a wire of this net must stay corners: where its
    /// pins are.
    fn held(&self, net: &str) -> impl Fn(Point) -> bool + '_ {
        let net = net.to_owned();
        move |point| {
            self.scene
                .pins()
                .iter()
                .any(|pin| pin.at == point && pin.signal.as_deref() == Some(net.as_str()))
        }
    }

    /// The path a wire would have with a segment dragged, if the wire
    /// is there.
    fn reshaped(&self, wire: &str, segment: usize, by: Point) -> Option<(&Wire, Vec<Point>)> {
        let wire = self
            .document
            .module()
            .geometry
            .wires
            .iter()
            .find(|each| each.id == wire)?;
        if segment + 1 >= wire.path.len() {
            return None;
        }
        Some((
            wire,
            reshape::drag_segment(&wire.path, segment, by, &self.held(&wire.net)),
        ))
    }

    /// Sets the path of a wire, or removes the wire if nothing is left
    /// of it.
    fn set_path(&mut self, wire: &Wire, path: Vec<Point>) {
        if path == wire.path {
            return;
        }
        let id = wire.id.clone();
        let command = if path.len() < 2 {
            Command::RemoveWire { id }
        } else {
            Command::SetPath {
                id,
                path,
                hand: true,
            }
        };
        self.apply(&[command]);
    }

    /// At the pointer, on a wire: adds a point to drag by, or if there
    /// is a bend there already, takes it out.
    fn bend(&mut self) {
        let sheet = self.view.to_sheet(self.pointer);
        let Some((id, segment, at)) = self.scene.segment_near(sheet, SNAP / self.view.zoom) else {
            self.message = Some("there is no wire here to bend".to_owned());
            return;
        };
        let id = id.to_owned();
        let Some(wire) = self
            .document
            .module()
            .geometry
            .wires
            .iter()
            .find(|wire| wire.id == id)
            .cloned()
        else {
            return;
        };
        let path = match wire.path.iter().position(|point| *point == at) {
            Some(corner) => reshape::remove_bend(&wire.path, corner, &self.held(&wire.net)),
            None => reshape::add_bend(&wire.path, segment, at)
                .ok_or_else(|| "there is no wire here to bend".to_owned()),
        };
        match path {
            Ok(path) => {
                self.selection = BTreeSet::from([wire.id.clone()]);
                self.set_path(&wire, path);
            }
            Err(reason) => self.message = Some(reason),
        }
    }

    /// Removes everything selected. An instance goes with its
    /// connections; the wires that reached it stay, with loose ends.
    fn delete_selection(&mut self) {
        let module = self.document.module();
        let mut group = Vec::new();
        for wire in module
            .geometry
            .wires
            .iter()
            .filter(|wire| self.selection.contains(&wire.id))
        {
            group.push(Command::RemoveWire {
                id: wire.id.clone(),
            });
        }
        for instance in module
            .instances
            .iter()
            .filter(|instance| self.selection.contains(&instance.id))
        {
            for pin in instance.conn.keys() {
                group.push(Command::Disconnect {
                    instance: instance.id.clone(),
                    pin: pin.clone(),
                });
            }
            group.push(Command::SetPlace {
                of: instance.id.clone(),
                place: None,
            });
            group.push(Command::RemoveInstance {
                id: instance.id.clone(),
            });
        }
        for port in module
            .ports
            .iter()
            .filter(|port| self.selection.contains(&port.id))
        {
            group.push(Command::SetPlace {
                of: port.id.clone(),
                place: None,
            });
            group.push(Command::RemovePort {
                id: port.id.clone(),
            });
        }
        self.apply(&group);
    }

    /// How wide a new net for an unconnected pin should be: the width of
    /// the pin, with the instance's parameter values put in.
    fn pin_width(&self, instance: &str, pin: &str) -> Expr {
        let module = self.document.module();
        let found = module.instances.iter().find(|each| each.id == instance);
        let block = found.and_then(|instance| library::block(&instance.of));
        let (Some(instance), Some(block)) = (found, block) else {
            return Expr::Int(1);
        };
        let Some(pin) = block.pins.iter().find(|each| each.name == pin) else {
            return Expr::Int(1);
        };
        pin.width.substitute(&|name| {
            let default = block
                .params
                .iter()
                .find(|(param, _)| *param == name)
                .map(|(_, value)| Expr::Int(*value));
            instance.params.get(name).cloned().or(default)
        })
    }

    /// The name of a port or net, for a message.
    fn signal_name(&self, id: &str) -> String {
        let module = self.document.module();
        let port = module
            .ports
            .iter()
            .find(|port| port.id == id)
            .map(|port| port.name.clone());
        let net = module
            .nets
            .iter()
            .find(|net| net.id == id)
            .map(|net| net.name.clone());
        port.or(net).unwrap_or_else(|| id.to_owned())
    }

    /// Finishes the wire in hand with this path and this end. Works out
    /// what net it is of, connecting open pins and joining nets as the
    /// wire says. Returns false, with a message, if it cannot be.
    fn finish_wire(&mut self, path: Vec<Point>, start: &Anchor, end: &Anchor) -> bool {
        if path.len() < 2 {
            return true;
        }
        let module = self.document.module();
        let is_net = |id: &str| module.nets.iter().any(|net| net.id == id);
        let mut group = Vec::new();
        let net = match (&start.net, &end.net) {
            (Some(a), Some(b)) if a == b => a.clone(),
            // Two nets become one. A port is kept and a net absorbed.
            (Some(a), Some(b)) => {
                let (keep, absorb) = if is_net(b) {
                    (a, b)
                } else if is_net(a) {
                    (b, a)
                } else {
                    let (a, b) = (self.signal_name(a), self.signal_name(b));
                    self.message = Some(format!("a wire cannot join the ports `{a}` and `{b}`"));
                    return false;
                };
                group.push(Command::MergeNets {
                    keep: keep.clone(),
                    absorb: absorb.clone(),
                });
                keep.clone()
            }
            (Some(net), None) | (None, Some(net)) => net.clone(),
            (None, None) => {
                let Some((instance, pin)) = start.open.as_ref().or(end.open.as_ref()) else {
                    self.message =
                        Some("a wire must start or end on a pin or on another wire".to_owned());
                    return false;
                };
                let width = self.pin_width(instance, pin);
                let module = self.document.module();
                let names = module
                    .ports
                    .iter()
                    .map(|port| port.name.as_str())
                    .chain(module.nets.iter().map(|net| net.name.as_str()));
                let name = Self::new_name("n", names);
                let id = self.new_id('n', &[]);
                group.push(Command::AddNet {
                    net: Net {
                        id: id.clone(),
                        name,
                        width,
                        note: String::new(),
                    },
                });
                id
            }
        };
        let mut opens: Vec<&(Id, String)> = start.open.iter().chain(end.open.iter()).collect();
        opens.dedup();
        for (instance, pin) in opens {
            group.push(Command::Connect {
                instance: instance.clone(),
                pin: pin.clone(),
                signal: net.clone(),
            });
        }
        let id = self.new_id('w', &[]);
        group.push(Command::AddWire {
            wire: Wire {
                id,
                net,
                path,
                hand: true,
            },
        });
        self.apply(&group)
    }

    /// The first reason the wire in hand could not carry on along these
    /// new corners, if there is one: it would run along a wire of a net
    /// that is neither the one it started on nor the one it ends on.
    fn blocked(&self, points: &[Point], start: &Anchor, end: Option<&Anchor>) -> Option<String> {
        let ours = |net: &str| {
            start.net.as_deref() == Some(net)
                || end.is_some_and(|end| end.net.as_deref() == Some(net))
        };
        let (wire, from, to) = runs_along(self.document.module(), points, &ours)?;
        let net = self.signal_name(&wire.net);
        Some(format!(
            "a wire cannot run along a wire of `{net}`, from ({}, {}) to ({}, {})",
            from.0, from.1, to.0, to.1
        ))
    }

    /// A press or a release with a wire in hand, at a screen point.
    /// `ends` says a release in the open ends the wire there.
    fn wire_to(&mut self, at: (f64, f64), ends: bool) {
        let State::Wiring { points, start, .. } = &self.state else {
            return;
        };
        let (points, start) = (points.clone(), start.clone());
        let (to, end, _) = self.snap(at);
        let last = *points.last().expect("a wire in hand has a start");
        let mut path = points.clone();
        path.extend(elbow(last, to));
        if let Some(reason) = self.blocked(&path[points.len() - 1..], &start, Some(&end)) {
            self.message = Some(reason);
            return;
        }
        // A press on a pin or wire ends the wire there. So does a press
        // where the last one was, in the open.
        if end.on_something || to == last || ends {
            if self.finish_wire(path, &start, &end) {
                self.state = State::Idle;
            }
        } else {
            self.state = State::Wiring {
                points: path,
                start,
                pressed: None,
            };
        }
    }

    // ---- what happened ----

    pub fn pointer_down(&mut self, x: f64, y: f64, button: Button, shift: bool) {
        self.pointer = (x, y);
        self.message = None;
        if button != Button::Left {
            self.panning = Some((x, y));
            return;
        }
        match self.tool.clone() {
            Tool::Select => {
                let picked = self
                    .scene
                    .pick(self.view.to_sheet((x, y)), PICK / self.view.zoom);
                match picked {
                    Some(target) if shift => {
                        if !self.selection.remove(target.id()) {
                            self.selection.insert(target.id().to_owned());
                        }
                    }
                    Some(target) => {
                        if !self.selection.contains(target.id()) {
                            self.selection = BTreeSet::from([target.id().to_owned()]);
                        }
                        let sheet = self.view.to_sheet((x, y));
                        let near = self.scene.segment_near(sheet, PICK / self.view.zoom);
                        let segment = near
                            .filter(|(wire, ..)| *wire == target.id())
                            .map(|(wire, segment, _)| (wire.to_owned(), segment));
                        self.state = State::Pressed {
                            at: (x, y),
                            segment,
                        };
                    }
                    None => {
                        if !shift {
                            self.selection.clear();
                        }
                        self.panning = Some((x, y));
                    }
                }
            }
            Tool::Place(block) => self.place(&block),
            Tool::Wire => {
                if matches!(self.state, State::Wiring { .. }) {
                    self.wire_to((x, y), false);
                } else {
                    let (at, start, _) = self.snap((x, y));
                    self.state = State::Wiring {
                        points: vec![at],
                        start,
                        pressed: Some((x, y)),
                    };
                }
            }
        }
    }

    pub fn pointer_move(&mut self, x: f64, y: f64) {
        if let Some(last) = self.panning {
            self.view.pan(x - last.0, y - last.1);
            self.panning = Some((x, y));
        }
        self.pointer = (x, y);
        let far = |from: (f64, f64)| (x - from.0).hypot(y - from.1) > DRAG;
        match &self.state {
            // A drag on a wire that alone is selected moves the segment
            // under the pointer. Any other drag moves the selection.
            State::Pressed { at, segment } if far(*at) => {
                self.state = match segment {
                    Some((wire, segment)) if self.selection.len() == 1 => State::Reshaping {
                        wire: wire.clone(),
                        segment: *segment,
                        from: *at,
                        by: (0, 0),
                    },
                    _ => State::Moving {
                        from: *at,
                        by: (0, 0),
                    },
                }
            }
            _ => {}
        }
        let dragged = |from: (f64, f64)| {
            let (start, now) = (self.view.to_sheet(from), self.view.to_sheet((x, y)));
            (
                (now.0 - start.0).round() as i32,
                (now.1 - start.1).round() as i32,
            )
        };
        match &mut self.state {
            State::Moving { from, .. } => {
                self.state = State::Moving {
                    from: *from,
                    by: dragged(*from),
                }
            }
            State::Reshaping { from, .. } => {
                let now = dragged(*from);
                if let State::Reshaping { by, .. } = &mut self.state {
                    *by = now;
                }
            }
            _ => {}
        }
    }

    pub fn pointer_up(&mut self, x: f64, y: f64) {
        self.pointer_move(x, y);
        self.panning = None;
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Moving { by, .. } => {
                if by != (0, 0) {
                    self.move_selection(by);
                }
            }
            State::Reshaping {
                wire, segment, by, ..
            } => {
                if let Some((wire, path)) = self.reshaped(&wire, segment, by) {
                    let wire = wire.clone();
                    self.set_path(&wire, path);
                }
            }
            // A wire started with a press and a drag ends where the
            // button comes up. One started with a press alone goes on.
            State::Wiring {
                points,
                start,
                pressed,
            } => {
                let dragged = pressed.is_some_and(|from| (x - from.0).hypot(y - from.1) > DRAG);
                self.state = State::Wiring {
                    points,
                    start,
                    pressed: None,
                };
                if dragged {
                    self.wire_to((x, y), true);
                    // Refused: a drag has no second try.
                    self.state = State::Idle;
                }
            }
            State::Pressed { .. } | State::Idle => {}
        }
    }

    /// A key. Returns whether it meant anything here.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        let wiring = matches!(self.state, State::Wiring { .. });
        self.message = None;
        match (key, ctrl) {
            ("z", true) | ("Z", true) if !shift => {
                self.undo();
            }
            ("z", true) | ("Z", true) | ("y", true) => {
                self.redo();
            }
            (_, true) => return false,
            ("Escape", _) => {
                // First gives up the gesture, then the tool.
                if wiring {
                    self.state = State::Idle;
                } else {
                    self.set_tool(Tool::Select);
                    self.selection.clear();
                }
                self.message = None;
            }
            ("Enter", _) if wiring => {
                // Ends the wire at its last corner, in the open.
                let State::Wiring { points, start, .. } =
                    std::mem::replace(&mut self.state, State::Idle)
                else {
                    unreachable!()
                };
                let end = Anchor {
                    net: None,
                    open: None,
                    on_something: false,
                };
                self.finish_wire(points, &start, &end);
            }
            ("Delete" | "Backspace", _) => self.delete_selection(),
            ("r" | "R", _) => match self.tool {
                Tool::Place(_) => self.turn = (self.turn + 90) % 360,
                _ => self.turn_selection(),
            },
            ("b" | "B", _) => self.bend(),
            ("w" | "W", _) => self.set_tool(Tool::Wire),
            ("s" | "S" | "v" | "V", _) => self.set_tool(Tool::Select),
            ("f" | "F", _) => self.fit(),
            _ => return false,
        }
        true
    }

    // ---- what to show ----

    pub fn status(&self) -> Status {
        let hover = match self.tool {
            Tool::Wire => self
                .snap(self.pointer)
                .2
                .map(|number| self.scene.pins()[number].label.clone()),
            _ => None,
        };
        Status {
            tool: match &self.tool {
                Tool::Select => "select".to_owned(),
                Tool::Wire => "wire".to_owned(),
                Tool::Place(block) => block.clone(),
            },
            selection: self.selection.iter().cloned().collect(),
            hover,
            message: self.message.clone(),
            wiring: matches!(self.state, State::Wiring { .. }),
            can_undo: self.document.can_undo(),
            can_redo: self.document.can_redo(),
        }
    }

    /// The display list: the module, and over it the selection and
    /// whatever the gesture in hand would make.
    pub fn items(&self) -> Vec<Item> {
        let mut items = self.scene.draw(&self.view);
        let view = &self.view;
        let selected = |id: &str| self.selection.contains(id);
        self.scene
            .outline(view, &selected, (0, 0), Style::Selected, &mut items);
        let screen = |point: Point| view.to_screen((f64::from(point.0), f64::from(point.1)));

        let preview = |items: &mut Vec<Item>, path: &[Point]| {
            for pair in path.windows(2) {
                items.push(Item::Line {
                    from: screen(pair[0]),
                    to: screen(pair[1]),
                    style: Style::Preview,
                });
            }
        };
        match &self.state {
            // Where the selection would go, and the wires that follow.
            State::Moving { by, .. } => {
                self.scene
                    .outline(view, &selected, *by, Style::Preview, &mut items);
                let to = |place: &crate::model::Place| (place.x + by.0, place.y + by.1, place.rot);
                for command in self.relocate(&to, (0, 0), true) {
                    if let Command::SetPath { path, .. } = command {
                        preview(&mut items, &path);
                    }
                }
            }
            State::Reshaping {
                wire, segment, by, ..
            } => {
                if let Some((_, path)) = self.reshaped(wire, *segment, *by) {
                    preview(&mut items, &path);
                }
            }
            _ => {}
        }
        // A wire that alone is selected shows its points, to drag by.
        if let (Some(id), 1) = (self.selection.first(), self.selection.len())
            && let Some(wire) = self
                .document
                .module()
                .geometry
                .wires
                .iter()
                .find(|wire| wire.id == *id)
        {
            for point in &wire.path {
                items.push(Item::Marker {
                    at: screen(*point),
                    radius: 3.0,
                    style: Style::Selected,
                });
            }
        }
        match &self.tool {
            Tool::Place(block) => {
                if let Some(symbol) = LibrarySymbols.symbol(block) {
                    let (x, y, rot) = self.place_at();
                    let place = crate::model::Place {
                        of: String::new(),
                        x,
                        y,
                        rot,
                    };
                    let (a, b) = (
                        screen(placed(&place, 0, 0)),
                        screen(placed(&place, symbol.width, symbol.height)),
                    );
                    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
                    items.push(Item::Rect {
                        x,
                        y,
                        width: (a.0 - b.0).abs(),
                        height: (a.1 - b.1).abs(),
                        style: Style::Preview,
                    });
                    for pin in &symbol.pins {
                        items.push(Item::Marker {
                            at: screen(placed(&place, pin.dx, pin.dy)),
                            radius: 2.0,
                            style: Style::Preview,
                        });
                    }
                }
            }
            Tool::Wire => {
                let (to, end, pin) = self.snap(self.pointer);
                if let State::Wiring { points, start, .. } = &self.state {
                    let last = *points.last().expect("a wire in hand has a start");
                    let mut path = points.clone();
                    path.extend(elbow(last, to));
                    // The part not yet put down is marked if it could
                    // not be.
                    for (number, pair) in path.windows(2).enumerate() {
                        let new = number + 1 >= points.len();
                        let style = if new && self.blocked(pair, start, Some(&end)).is_some() {
                            Style::Error
                        } else {
                            Style::Preview
                        };
                        items.push(Item::Line {
                            from: screen(pair[0]),
                            to: screen(pair[1]),
                            style,
                        });
                    }
                }
                // What a press here would connect to.
                let style = if pin.is_some() {
                    Style::Hover
                } else {
                    Style::Preview
                };
                let radius = if pin.is_some() { 5.0 } else { 2.0 };
                items.push(Item::Marker {
                    at: screen(to),
                    radius,
                    style,
                });
            }
            Tool::Select => {}
        }
        items
    }
}
