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

use crate::draw::{Item, Scene, Style, Target, Values};
use crate::edit::{Command, Document};
use crate::expr::Expr;
use crate::geometry::{dangling_ends, disagreements, runs_along, unrouted};
use crate::model::{
    Dir, Id, Instance, Module, Net, ParamDef, Port, Probe, Radix, Show, Side, Wire, fresh_id,
};
use crate::reshape;
use crate::symbol::{Parts, Symbols, pin_points, placed};
use crate::view::View;

/// How near the pointer must be to a pin or a wire to snap to it, and to
/// a wire to pick it, in screen pixels.
pub const SNAP: f64 = 12.0;
pub const PICK: f64 = 6.0;
/// How far the pointer must move with the button down before a press is
/// a drag, in screen pixels.
pub const DRAG: f64 = 4.0;

type Point = (i32, i32);

/// What was copied: instances and ports with where they were, the nets
/// that went wholly with them, and the wires of what went. A pin on a
/// signal that did not go is left unconnected in a copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    ports: Vec<(Port, (i32, i32, u16))>,
    nets: Vec<Net>,
    instances: Vec<(Instance, (i32, i32, u16))>,
    wires: Vec<Wire>,
    /// Of a state machine: states, and the transitions between them.
    states: Vec<crate::fsm::State>,
    transitions: Vec<crate::fsm::Transition>,
}

impl Clip {
    /// How many instances, ports and wires it holds.
    pub fn len(&self) -> usize {
        self.ports.len()
            + self.instances.len()
            + self.wires.len()
            + self.states.len()
            + self.transitions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The corner above and left of all of it.
    fn corner(&self) -> Point {
        let places = self.ports.iter().map(|(_, place)| (place.0, place.1));
        let places = places.chain(self.instances.iter().map(|(_, place)| (place.0, place.1)));
        let points = self.wires.iter().flat_map(|wire| wire.path.iter().copied());
        places
            .chain(points)
            .fold((i32::MAX, i32::MAX), |corner, point| {
                (corner.0.min(point.0), corner.1.min(point.1))
            })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Tool {
    /// Press to select, drag what is selected to move it.
    Select,
    /// Press on a pin or a wire, then on corners, then on a pin or wire.
    Wire,
    /// Press to put down an instance of this block or module. It is
    /// then selected and the tool is Select again; with shift held the
    /// tool stays, for another.
    Place(String),
    /// Press to put down a new port of the module, in the same way.
    Port(Dir),
}

/// The ways a probe's value is written, by the name the page uses, and
/// `none` for no probe.
pub const RADIXES: [(&str, Option<Radix>); 7] = [
    ("none", None),
    ("hex", Some(Radix::Hex)),
    ("binary", Some(Radix::Bin)),
    ("decimal", Some(Radix::Dec)),
    ("signed", Some(Radix::Signed)),
    ("operation", Some(Radix::Op)),
    ("state", Some(Radix::State)),
];

pub fn radix_name(radix: Radix) -> &'static str {
    let found = RADIXES.iter().find(|(_, each)| *each == Some(radix));
    found.expect("every radix has a name").0
}

/// One thing that can be read, and perhaps set, about what is selected.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Field {
    /// What to give [`Editor::set`] to change it.
    pub key: String,
    pub label: String,
    pub value: String,
    /// What it is when left empty, such as a parameter's default.
    pub hint: String,
    /// If not empty, the values it may have.
    pub choices: Vec<String>,
    /// True if it is only shown.
    pub fixed: bool,
}

/// What can be read and set about what is selected, or about the module
/// when nothing is.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Properties {
    /// Such as `instance count` or `port clk`.
    pub title: String,
    /// The ID the fields belong to: of an instance, a port or a net,
    /// or empty for the module.
    pub id: Id,
    pub fields: Vec<Field>,
    /// Of a port or net: what it is connected to, what drives it first.
    pub links: Vec<Link>,
    /// Of a port or net: how many wires it is drawn as.
    pub wires: usize,
}

/// A pin a port or net is on: of an instance, or a port of the module.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Link {
    pub role: Role,
    /// Such as `count_a.clk`, or `input clk` for a port of the module.
    pub text: String,
    /// The instance or port, to go to.
    pub id: Id,
}

/// Which way a value goes through a pin, seen from the net: what drives
/// it, what both drives and takes it, and what takes it.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Role {
    Drives,
    Both,
    Takes,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Drives => "drives",
            Role::Both => "both",
            Role::Takes => "takes",
        }
    }
}

/// Something about the module that is allowed and unfinished, or wrong.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Problem {
    pub text: String,
    /// Where on the sheet it is, if it is anywhere.
    pub at: Option<(i32, i32)>,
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
    /// A transition of a state machine is being drawn from a state. Where
    /// the button went down, until it comes up.
    Linking {
        from: Id,
        pressed: Option<(f64, f64)>,
    },
    /// A box is being drawn from a press on nothing, to select what it
    /// holds. `from` is where the button went down, on the screen; with
    /// `shift` what it finds is added to the selection, with `ctrl` each
    /// is taken out if it was in and put in if it was not.
    Boxing {
        from: (f64, f64),
        shift: bool,
        ctrl: bool,
    },
}

/// The keys held with a press of a button.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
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
    parts: Parts,
    document: Document,
    scene: Scene,
    view: View,
    tool: Tool,
    selection: BTreeSet<Id>,
    state: State,
    /// Where the pointer was when the view began to be dragged.
    panning: Option<(f64, f64)>,
    /// Where the right button went down, until it comes up or the
    /// pointer has moved far enough to be dragging the sheet.
    right: Option<(f64, f64)>,
    /// Where a right click with the select tool asked for a menu, until
    /// the menu is taken.
    menu: Option<(f64, f64)>,
    /// What trying a state machine found, worked out when asked for and
    /// kept until the module changes: the revision it is of, and it.
    analysis: std::cell::RefCell<Option<(u64, Option<crate::fsm_analysis::Analysis>)>>,
    pointer: (f64, f64),
    /// The pointer is off the sheet: what is being placed is not drawn.
    away: bool,
    /// The rotation the next placed instance will have.
    turn: u16,
    message: Option<String>,
    seed: u64,
    /// Goes up whenever the module may have changed.
    revision: u64,
    /// What the signals carry, while the module is being simulated.
    values: Option<Values>,
    /// The input port last pressed and let go where it was, while
    /// simulating, until it is asked for.
    pressed_input: Option<Id>,
    /// An input shown as a button that is being held down while
    /// simulating: it is 1 until the pointer is let go.
    held_input: Option<Id>,
    /// The values of the module's parameters as the instance it is
    /// being looked at as, if it is looked at as one. Without, its own
    /// defaults.
    context: Option<BTreeMap<String, u64>>,
    /// The ports and nets that are probed from outside, as the instance
    /// the module is looked at as.
    marks: Vec<Id>,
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
        let parts = Parts::library();
        let document = Document::new(module, &parts)?;
        Ok(Editor::start(document, parts, width, height, seed))
    }

    /// Starts editing a module of a project, drawn from the library and
    /// from `parts`. It need only be well formed: what is wrong between
    /// its drawing and its netlist is listed by [`Editor::problems`], and
    /// can be put right.
    pub fn open(
        module: Module,
        parts: Parts,
        width: f64,
        height: f64,
        seed: u64,
    ) -> Result<Editor, String> {
        let document = Document::open(module)?;
        Ok(Editor::start(document, parts, width, height, seed))
    }

    fn start(document: Document, parts: Parts, width: f64, height: f64, seed: u64) -> Editor {
        let scene = Scene::new(document.module(), &parts);
        let mut editor = Editor {
            parts,
            document,
            scene,
            view: View::new(width, height),
            tool: Tool::Select,
            selection: BTreeSet::new(),
            state: State::Idle,
            panning: None,
            right: None,
            menu: None,
            analysis: std::cell::RefCell::new(None),
            away: false,
            pointer: (0.0, 0.0),
            turn: 0,
            message: None,
            seed,
            revision: 0,
            values: None,
            pressed_input: None,
            held_input: None,
            context: None,
            marks: Vec::new(),
        };
        editor.fit();
        editor
    }

    /// A number that goes up whenever the module may have changed, so
    /// that what is worked out from it need not be worked out again
    /// until then.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Gives the editor what the signals carry, to draw on the wires, or
    /// with `None` takes that away.
    pub fn set_values(&mut self, values: Option<Values>) {
        self.values = values;
    }

    pub fn values(&self) -> Option<&Values> {
        self.values.as_ref()
    }

    /// The input port that was pressed and let go without being
    /// dragged, while simulating, since this was last asked: a press on
    /// an input is how it is given another value. The page does that,
    /// since the simulator is its to talk to.
    pub fn take_pressed_input(&mut self) -> Option<Id> {
        self.pressed_input.take()
    }

    /// The input shown as a button that a press has just begun to hold
    /// down, while simulating. Asked once, as a press is.
    pub fn take_held_input(&mut self) -> Option<Id> {
        self.held_input.take()
    }

    pub fn parts(&self) -> &Parts {
        &self.parts
    }

    /// Tells the editor that the other modules of the project have
    /// changed. Symbols are drawn again from them.
    pub fn set_parts(&mut self, parts: Parts) {
        if parts != self.parts {
            self.parts = parts;
            self.state = State::Idle;
            self.changed();
        }
    }

    pub fn module(&self) -> &Module {
        self.document.module()
    }

    /// Shows the module as an instance of it: its parameters have these
    /// values, and its widths follow from them. With `None`, as itself,
    /// with its defaults.
    pub fn set_context(&mut self, context: Option<BTreeMap<String, u64>>) {
        // Drawn again only if the values are other than they were: as
        // the top, or as an instance that gives none, they are the
        // defaults it had.
        let before = self.params();
        self.context = context;
        if self.params() != before {
            self.changed();
        }
    }

    /// The values of the module's parameters as it is being shown.
    pub fn params(&self) -> BTreeMap<String, u64> {
        match &self.context {
            Some(context) => context.clone(),
            None => self.document.module().default_params(),
        }
    }

    /// The instance drawn at a point of the screen, if one is there.
    pub fn instance_at(&self, x: f64, y: f64) -> Option<Id> {
        let found = self
            .scene
            .pick(self.view.to_sheet((x, y)), PICK / self.view.zoom);
        match found {
            Some(Target::Instance(id)) => Some(id),
            _ => None,
        }
    }

    /// Where a menu was asked for, once: the next call has none.
    pub fn take_menu(&mut self) -> Option<(f64, f64)> {
        self.menu.take()
    }

    /// Whether any instance is selected: what R would turn.
    pub fn turnable(&self) -> bool {
        let instances = &self.document.module().instances;
        instances
            .iter()
            .any(|instance| self.selection.contains(&instance.id))
    }

    /// The one instance that is selected, if one is and nothing else.
    pub fn selected_instance(&self) -> Option<&Id> {
        let mut selected = self.selection.iter();
        let (Some(id), None) = (selected.next(), selected.next()) else {
            return None;
        };
        let instances = &self.document.module().instances;
        instances.iter().any(|each| each.id == *id).then_some(id)
    }

    /// Selects one thing by its ID, if it is there, and nothing else.
    pub fn select(&mut self, id: &str) {
        self.selection.clear();
        if self.document.module().ids().any(|each| each == id) {
            self.selection.insert(id.to_owned());
        }
    }

    /// Adds one thing to what is selected, by its ID, if it is there.
    pub fn select_also(&mut self, id: &str) {
        if self.document.module().ids().any(|each| each == id) {
            self.selection.insert(id.to_owned());
        }
    }

    /// True while a wire is being drawn.
    pub fn wiring(&self) -> bool {
        matches!(self.state, State::Wiring { .. } | State::Linking { .. })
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

    /// Forgets what it said: as when what it refused was done another way.
    pub fn forget_message(&mut self) {
        self.message = None;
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
        match self.document.apply(group, &self.parts) {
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
        self.revision += 1;
        self.scene = Scene::of_instance(
            self.document.module(),
            &self.parts,
            &self.params(),
            &self.marks,
        );
        let module = self.document.module();
        let known: BTreeSet<&str> = module.ids().collect();
        self.selection.retain(|id| known.contains(id.as_str()));
    }

    /// How many steps have been made and not taken back.
    pub fn steps(&self) -> usize {
        self.document.steps()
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

    /// An ID of a kind that nothing in the module has.
    pub fn fresh(&mut self, kind: char) -> Id {
        self.new_id(kind, &[])
    }

    /// Marks these ports and nets as probed from outside: the module is
    /// looked at as an instance, and these are the signals of it that
    /// the design's top module has probes on.
    pub fn set_marks(&mut self, marks: Vec<Id>) {
        if marks != self.marks {
            self.marks = marks;
            self.changed();
        }
    }

    fn new_id(&mut self, kind: char, also: &[Id]) -> Id {
        let module = self.document.module();
        let taken =
            |id: &str| module.ids().any(|each| each == id) || also.iter().any(|each| each == id);
        fresh_id(kind, &mut self.seed, &taken)
    }

    /// An instance's name, as it is when it is placed: what it is an
    /// instance of, `_`, and the first number from 0 that nothing in
    /// `taken` has, as `alu_0`. The Verilog names its instance so.
    fn instance_name<'a>(of: &str, taken: impl Iterator<Item = &'a str>) -> String {
        let taken: BTreeSet<&str> = taken.collect();
        (0..)
            .map(|number| format!("{of}_{number}"))
            .find(|name| !taken.contains(name.as_str()))
            .expect("a number is free")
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

    /// What is selected, as a clip to paste, and then taken away, as a
    /// press of Delete would; none, with why, if nothing that can be
    /// copied is selected, and then nothing goes.
    pub fn cut(&mut self) -> Option<Clip> {
        let clip = self.copy()?;
        self.delete_selection();
        Some(clip)
    }

    /// What is selected, as a clip to paste; none, with why, if nothing
    /// that can be is.
    pub fn copy(&mut self) -> Option<Clip> {
        if self.is_machine() {
            let (states, transitions) =
                crate::fsm_edit::copied(self.document.module(), &self.selection);
            if states.is_empty() {
                self.message = Some("select states to copy".to_owned());
                return None;
            }
            return Some(Clip {
                states,
                transitions,
                ..Clip::default()
            });
        }
        let module = self.document.module();
        let places = &module.geometry.places;
        let place = |id: &str| {
            places
                .iter()
                .find(|place| place.of == id)
                .map(|place| (place.x, place.y, place.rot))
        };
        let selected = |id: &str| self.selection.contains(id);
        // Every instance with a pin on the signal is going.
        let all_pins_go = |signal: &str| {
            module
                .instances
                .iter()
                .filter(|instance| instance.conn.values().any(|on| on == signal))
                .all(|instance| selected(&instance.id))
        };
        let has_pins = |signal: &str| {
            module.instances.iter().any(|instance| {
                selected(&instance.id) && instance.conn.values().any(|on| on == signal)
            })
        };
        let ports: Vec<(Port, (i32, i32, u16))> = module
            .ports
            .iter()
            .filter(|port| selected(&port.id))
            .filter_map(|port| Some((port.clone(), place(&port.id)?)))
            .collect();
        let wire_selected = |net: &str| {
            module
                .geometry
                .wires
                .iter()
                .any(|wire| wire.net == net && selected(&wire.id))
        };
        let nets: Vec<Net> = module
            .nets
            .iter()
            .filter(|net| all_pins_go(&net.id) && (has_pins(&net.id) || wire_selected(&net.id)))
            .cloned()
            .collect();
        let goes = |signal: &str| {
            ports.iter().any(|(port, _)| port.id == signal)
                || nets.iter().any(|net| net.id == signal)
        };
        let instances: Vec<(Instance, (i32, i32, u16))> = module
            .instances
            .iter()
            .filter(|instance| selected(&instance.id))
            .filter_map(|instance| {
                let mut instance = instance.clone();
                instance.conn.retain(|_, signal| goes(signal));
                let at = place(&instance.id)?;
                Some((instance, at))
            })
            .collect();
        let wires: Vec<Wire> = module
            .geometry
            .wires
            .iter()
            .filter(|wire| goes(&wire.net) && (selected(&wire.id) || all_pins_go(&wire.net)))
            .cloned()
            .collect();
        let clip = Clip {
            ports,
            nets,
            instances,
            wires,
            ..Clip::default()
        };
        if clip.is_empty() {
            self.message = Some("select something to copy".to_owned());
            return None;
        }
        Some(clip)
    }

    /// Puts down a copy of a clip, with new IDs and names, as one step,
    /// and selects it. With `at` its corner is there, at the pointer;
    /// without, it is a little below and right of where it was copied
    /// from. Where it would land on something, it is moved on down.
    pub fn paste(&mut self, clip: &Clip, at_pointer: bool) -> bool {
        if clip.is_empty() {
            self.message = Some("nothing has been copied".to_owned());
            return false;
        }
        if !clip.states.is_empty() {
            return self.paste_states(clip, at_pointer);
        }
        if self.is_machine() {
            self.message = Some("a state machine takes states, not blocks".to_owned());
            return false;
        }
        // New IDs and names, for everything at once.
        let mut ids: BTreeMap<Id, Id> = BTreeMap::new();
        let mut taken: Vec<Id> = Vec::new();
        let old: Vec<(char, Id)> = clip
            .ports
            .iter()
            .map(|(port, _)| ('p', port.id.clone()))
            .chain(clip.nets.iter().map(|net| ('n', net.id.clone())))
            .chain(
                clip.instances
                    .iter()
                    .map(|(instance, _)| ('u', instance.id.clone())),
            )
            .chain(clip.wires.iter().map(|wire| ('w', wire.id.clone())))
            .collect();
        for (kind, id) in old {
            let new = self.new_id(kind, &taken);
            taken.push(new.clone());
            ids.insert(id, new);
        }
        let module = self.document.module();
        let mut signal_names: Vec<String> = module
            .ports
            .iter()
            .map(|port| port.name.clone())
            .chain(module.nets.iter().map(|net| net.name.clone()))
            .collect();
        let mut instance_names: Vec<String> = module
            .instances
            .iter()
            .map(|instance| instance.name.clone())
            .collect();
        let mut signal_name = |name: &str| {
            let new = Self::new_name(&format!("{name}_"), signal_names.iter().map(String::as_str));
            signal_names.push(new.clone());
            new
        };
        let ports: Vec<(Port, (i32, i32, u16))> = clip
            .ports
            .iter()
            .map(|(port, place)| {
                let port = Port {
                    id: ids[&port.id].clone(),
                    name: signal_name(&port.name),
                    ..port.clone()
                };
                (port, *place)
            })
            .collect();
        let nets: Vec<Net> = clip
            .nets
            .iter()
            .map(|net| Net {
                id: ids[&net.id].clone(),
                name: signal_name(&net.name),
                ..net.clone()
            })
            .collect();
        let instances: Vec<(Instance, (i32, i32, u16))> = clip
            .instances
            .iter()
            .map(|(instance, place)| {
                let name =
                    Self::instance_name(&instance.of, instance_names.iter().map(String::as_str));
                instance_names.push(name.clone());
                let instance = Instance {
                    id: ids[&instance.id].clone(),
                    name,
                    conn: instance
                        .conn
                        .iter()
                        .map(|(pin, signal)| (pin.clone(), ids[signal].clone()))
                        .collect(),
                    ..instance.clone()
                };
                (instance, *place)
            })
            .collect();
        let count = module.ports.len();
        let group = |by: Point| {
            let mut group = Vec::new();
            for (index, (port, place)) in ports.iter().enumerate() {
                group.push(Command::AddPort {
                    index: count + index,
                    port: port.clone(),
                });
                group.push(Command::SetPlace {
                    of: port.id.clone(),
                    place: Some((place.0 + by.0, place.1 + by.1, place.2)),
                });
            }
            for net in &nets {
                group.push(Command::AddNet { net: net.clone() });
            }
            for (instance, place) in &instances {
                group.push(Command::AddInstance {
                    instance: instance.clone(),
                });
                group.push(Command::SetPlace {
                    of: instance.id.clone(),
                    place: Some((place.0 + by.0, place.1 + by.1, place.2)),
                });
            }
            for wire in &clip.wires {
                group.push(Command::AddWire {
                    wire: Wire {
                        id: ids[&wire.id].clone(),
                        net: ids[&wire.net].clone(),
                        path: wire
                            .path
                            .iter()
                            .map(|(x, y)| (x + by.0, y + by.1))
                            .collect(),
                        hand: wire.hand,
                    },
                });
            }
            group
        };
        let start = if at_pointer {
            let (corner, pointer) = (clip.corner(), self.grid(self.pointer));
            (pointer.0 - corner.0, pointer.1 - corner.1)
        } else {
            (2, 2)
        };
        let step = if at_pointer { (0, 2) } else { (2, 2) };
        let groups: Vec<Vec<Command>> = (0..20)
            .map(|n| group((start.0 + step.0 * n, start.1 + step.1 * n)))
            .collect();
        if self.apply_first(groups.clone()).is_none() {
            // Said why, as the first place was refused.
            self.apply(&groups[0]);
            return false;
        }
        self.state = State::Idle;
        self.set_tool(Tool::Select);
        self.selection = ids
            .iter()
            .filter(|(old, _)| !clip.nets.iter().any(|net| net.id == **old))
            .map(|(_, new)| new.clone())
            .collect();
        true
    }

    /// Puts down a copy of what is selected, beside it.
    pub fn duplicate(&mut self) -> bool {
        match self.copy() {
            Some(clip) => self.paste(&clip, false),
            None => {
                self.message = Some("select something to duplicate".to_owned());
                false
            }
        }
    }

    /// After something was put down: it is selected, to be moved or
    /// have its properties set, and the tool is given up, unless `more`
    /// says another is to follow.
    fn put_down(&mut self, id: Id, more: bool) {
        if !more {
            self.set_tool(Tool::Select);
            self.selection = BTreeSet::from([id]);
        }
    }

    /// What a name of the palette places: a block or module of that
    /// name with nothing set, or, for a preset such as `nand3`, the
    /// block it is with its parameters set.
    fn placed_as(name: &str) -> (String, BTreeMap<String, Expr>) {
        match crate::library::preset(name) {
            Some((block, set)) => (
                block.name.to_owned(),
                set.into_iter()
                    .map(|(name, value)| (name.to_owned(), Expr::Int(value)))
                    .collect(),
            ),
            None => (name.to_owned(), BTreeMap::new()),
        }
    }

    /// Puts down an instance of a block where the pointer is.
    fn place(&mut self, block: &str, more: bool) {
        if block == "state" {
            self.place_state(more);
            return;
        }
        if self.is_machine() {
            self.message =
                Some("a state machine holds states; blocks go in a drawing of blocks".to_owned());
            return;
        }
        if let Some(why) = self.parts.refused(block) {
            self.message = Some(why.to_owned());
            return;
        }
        let (of, params) = Self::placed_as(block);
        if self.parts.symbol(&of).is_none() {
            self.message = Some(format!("there is no block `{block}`"));
            return;
        }
        let id = self.new_id('u', &[]);
        let name = Self::instance_name(
            &of,
            self.module()
                .instances
                .iter()
                .map(|instance| instance.name.as_str()),
        );
        let instance = Instance {
            id: id.clone(),
            name,
            of,
            params,
            conn: BTreeMap::new(),
            note: String::new(),
        };
        let place = Some(self.place_at());
        let group = [
            Command::AddInstance { instance },
            Command::SetPlace {
                of: id.clone(),
                place,
            },
        ];
        if self.apply(&group) {
            self.put_down(id, more);
        }
    }

    /// What trying the state machine finds, once for each change.
    pub fn analysis(&self) -> Option<crate::fsm_analysis::Analysis> {
        let mut kept = self.analysis.borrow_mut();
        if let Some((revision, analysis)) = kept.as_ref()
            && *revision == self.revision
        {
            return analysis.clone();
        }
        let module = self.document.module();
        let analysis = module
            .fsm
            .as_ref()
            .and_then(|fsm| crate::fsm_analysis::analyse(module, fsm));
        *kept = Some((self.revision, analysis.clone()));
        analysis
    }

    /// What is wrong with a state machine, as trying it finds: states it
    /// never reaches, transitions never taken, states it never leaves or
    /// never comes back from, and states that are the same. Each at the
    /// state it is about.
    fn machine_problems(&self) -> Vec<Problem> {
        let (Some(fsm), Some(analysis)) = (self.document.module().fsm.as_ref(), self.analysis())
        else {
            return Vec::new();
        };
        let name = |id: &str| {
            fsm.state(id)
                .map_or(id.to_owned(), |state| state.name.clone())
        };
        let at = |id: &str| fsm.state(id).map(|state| (state.x, state.y));
        let start = name(&fsm.start);
        // What holds for the ways tried, when not every way was.
        let tried = match analysis.every_way {
            true => String::new(),
            false => format!(", for the {} ways of the inputs tried", analysis.ways),
        };
        let transition = |id: &str| {
            let found = fsm.transitions.iter().find(|each| each.id == id);
            found.map_or((id.to_owned(), None), |each| {
                (
                    format!(
                        "the transition from `{}` to `{}`",
                        name(&each.from),
                        name(&each.to)
                    ),
                    at(&each.from),
                )
            })
        };
        let mut problems = Vec::new();
        for id in &analysis.unreachable {
            problems.push(Problem {
                text: format!(
                    "state `{}` is never reached from the start, `{start}`{tried}",
                    name(id)
                ),
                at: at(id),
            });
        }
        for id in &analysis.never {
            let (what, at) = transition(id);
            problems.push(Problem {
                text: format!("{what} is never taken: its condition is never 1{tried}"),
                at,
            });
        }
        for id in &analysis.dead {
            let (what, at) = transition(id);
            problems.push(Problem {
                text: format!(
                    "{what} is never taken: one before it is, wherever it would be{tried}"
                ),
                at,
            });
        }
        for id in &analysis.stuck {
            problems.push(Problem {
                text: format!(
                    "the machine never leaves `{}` but by its reset{tried}",
                    name(id)
                ),
                at: at(id),
            });
        }
        for id in &analysis.no_way_back {
            problems.push(Problem {
                text: format!(
                    "from `{}` the machine never comes back to the start, `{start}`, but by its reset{tried}",
                    name(id)
                ),
                at: at(id),
            });
        }
        for group in &analysis.same {
            let names: Vec<String> = group.iter().map(|id| format!("`{}`", name(id))).collect();
            problems.push(Problem {
                text: format!(
                    "states {} are the same: one is enough, and \"merge into\" in a state's properties makes it so",
                    names.join(" and ")
                ),
                at: at(&group[0]),
            });
        }
        problems
    }

    /// Whether the module is a state machine.
    pub fn is_machine(&self) -> bool {
        self.document.module().fsm.is_some()
    }

    /// Makes the module `next`, as one step: how a state machine is
    /// changed.
    fn become_module(&mut self, next: Module) -> bool {
        self.apply(&[Command::Become {
            module: Box::new(next),
        }])
    }

    /// New IDs of a kind, none the same as another, for an edit made of
    /// several new things.
    fn fresh_ids(&mut self) -> impl FnMut(char) -> Id + '_ {
        let mut taken: Vec<Id> = Vec::new();
        move |kind| {
            let id = self.new_id(kind, &taken);
            taken.push(id.clone());
            id
        }
    }

    /// Puts down a state where the pointer is. A module with nothing in
    /// it becomes a state machine.
    fn place_state(&mut self, more: bool) {
        let module = self.document.module().clone();
        let names: Vec<String> = module
            .fsm
            .iter()
            .flat_map(|fsm| fsm.states.iter().map(|state| state.name.clone()))
            .collect();
        let name = Self::new_name("s", names.iter().map(String::as_str));
        let at = self.grid(self.pointer);
        let (id, made) = {
            let mut fresh = self.fresh_ids();
            let id = fresh('s');
            let made = crate::fsm_edit::add_state(&module, id.clone(), name, at, &mut fresh);
            (id, made)
        };
        match made {
            Ok(next) => {
                if self.become_module(next) {
                    self.put_down(id, more);
                }
            }
            Err(why) => self.message = Some(why),
        }
    }

    /// A transition from one state to another, put in and selected.
    fn link(&mut self, from: &str, to: &str) {
        let module = self.document.module().clone();
        let id = self.new_id('t', &[]);
        match crate::fsm_edit::add_transition(&module, id.clone(), from, to) {
            Ok(next) => {
                if self.become_module(next) {
                    self.put_down(id, false);
                }
            }
            Err(why) => self.message = Some(why),
        }
    }

    /// The state at a screen point, if one is there.
    fn state_at(&self, at: (f64, f64)) -> Option<Id> {
        match self
            .scene
            .pick(self.view.to_sheet(at), PICK / self.view.zoom)
        {
            Some(crate::draw::Target::State(id)) => Some(id),
            _ => None,
        }
    }

    /// Pastes states and the transitions between them into a state
    /// machine: at the pointer, or beside where they were.
    fn paste_states(&mut self, clip: &Clip, at_pointer: bool) -> bool {
        let corner = clip
            .states
            .iter()
            .fold((i32::MAX, i32::MAX), |corner, state| {
                (corner.0.min(state.x), corner.1.min(state.y))
            });
        let by = match at_pointer {
            true => {
                let pointer = self.grid(self.pointer);
                (pointer.0 - corner.0, pointer.1 - corner.1)
            }
            false => (4, 4),
        };
        let module = self.document.module().clone();
        let made = {
            let mut fresh = self.fresh_ids();
            crate::fsm_edit::pasted(&module, &clip.states, &clip.transitions, by, &mut fresh)
        };
        match made {
            Ok((next, ids)) => {
                if !self.become_module(next) {
                    return false;
                }
                self.state = State::Idle;
                self.set_tool(Tool::Select);
                self.selection = ids.into_iter().collect();
                true
            }
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// Puts down a new port of the module where the pointer is.
    fn place_port(&mut self, dir: Dir, more: bool) {
        let id = self.new_id('p', &[]);
        let module = self.document.module();
        let stem = match dir {
            Dir::In => "in",
            Dir::Out => "out",
            Dir::InOut => "io",
        };
        let signals = module.ports.iter().map(|port| port.name.as_str());
        let name = Self::new_name(
            stem,
            signals.chain(module.nets.iter().map(|net| net.name.as_str())),
        );
        let index = module.ports.len();
        let (x, y) = self.grid(self.pointer);
        let port = Port {
            id: id.clone(),
            name,
            dir,
            width: Expr::Int(1),
            side: Default::default(),
            show: Default::default(),
            note: String::new(),
            start: None,
        };
        let group = [
            Command::AddPort { index, port },
            Command::SetPlace {
                of: id.clone(),
                place: Some((x, y, 0)),
            },
        ];
        if self.apply(&group) {
            self.put_down(id, more);
        }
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
            pin_points(module, &self.parts),
            pin_points(&after, &self.parts),
        );
        let moves: Vec<(Point, Point, &str)> = old
            .iter()
            .zip(&new)
            .filter(|(old, new)| old.at != new.at)
            .filter_map(|(old, new)| Some((old.at, new.at, old.signal?)))
            .collect();
        self.shift_wires(by, &mut group);
        let selected = |wire: &Wire| self.selection.contains(&wire.id);
        follow_wires(module, &moves, &new, &selected, &mut group);
        group
    }

    /// What takes the ends of this module's wires that are on pins of its
    /// instances from where its parts put the pins now to where `parts`
    /// puts them, as when a block's pins are put anew. Nothing if no pin
    /// of a placed instance moves.
    pub fn follow_parts(&self, parts: &Parts) -> Vec<Command> {
        follow_symbols(self.document.module(), &self.parts, parts)
    }
}

/// What takes the ends of `module`'s wires that are on pins of its
/// instances from where `old` puts the pins to where `new` puts them.
/// Nothing if no pin of a placed instance moves.
pub fn follow_symbols(module: &Module, old: &dyn Symbols, new: &dyn Symbols) -> Vec<Command> {
    let (old, new) = (pin_points(module, old), pin_points(module, new));
    // Each pin by its instance and name: the order of a symbol's pins may
    // be what changed.
    let moves: Vec<(Point, Point, &str)> = old
        .iter()
        .filter(|pin| pin.pin.is_some())
        .filter_map(|pin| {
            let now = new.iter().find(|now| now.label == pin.label)?;
            (now.at != pin.at).then_some((pin.at, now.at, pin.signal?))
        })
        .collect();
    let mut group = Vec::new();
    if !moves.is_empty() {
        follow_wires(module, &moves, &new, &|_| false, &mut group);
    }
    group
}

impl Editor {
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
        if self.is_machine() {
            let next = crate::fsm_edit::move_by(self.document.module(), &self.selection, by);
            self.become_module(next);
            return;
        }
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
                .find(|instance| instance.id == place.of);
            let symbol = of.and_then(|of| self.parts.symbol_of(of))?;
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
        if self.is_machine() {
            // States and transitions, and ports with their places.
            let mut next = crate::fsm_edit::remove(self.document.module(), &self.selection);
            next.ports.retain(|port| !self.selection.contains(&port.id));
            let selection = &self.selection;
            next.geometry
                .places
                .retain(|place| !selection.contains(&place.of));
            next.probes
                .retain(|probe| !(probe.is_own() && selection.contains(&probe.of)));
            self.become_module(next);
            return;
        }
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
            // The probes on what is inside it go with it.
            let inside = |probe: &&Probe| probe.via.first() == Some(&instance.id);
            for probe in module.probes.iter().filter(inside) {
                group.push(Command::RemoveProbe {
                    id: probe.id.clone(),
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
            let on_it = |probe: &&Probe| probe.is_own() && probe.of == port.id;
            for probe in module.probes.iter().filter(on_it) {
                group.push(Command::RemoveProbe {
                    id: probe.id.clone(),
                });
            }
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
        let part = found.and_then(|instance| self.parts.part_of(instance));
        let (Some(instance), Some(part)) = (found, part) else {
            return Expr::Int(1);
        };
        let Some((_, _, width, _)) = part.pins.iter().find(|(name, ..)| name == pin) else {
            return Expr::Int(1);
        };
        width.substitute(&|name| {
            let default = part
                .params
                .iter()
                .find(|(param, _)| param == name)
                .map(|(_, value)| value.clone());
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
                // A probe on the net that goes moves to the one that
                // stays, unless that has one already.
                let own = module.probes.iter().filter(|probe| probe.is_own());
                let kept = own.clone().any(|probe| probe.of == *keep);
                let probed = module.probes.iter().enumerate();
                let going = |probe: &Probe| probe.is_own() && probe.of == *absorb;
                for (index, probe) in probed.filter(|(_, probe)| going(probe)) {
                    group.push(Command::RemoveProbe {
                        id: probe.id.clone(),
                    });
                    if !kept {
                        group.push(Command::AddProbe {
                            index,
                            probe: crate::model::Probe {
                                of: keep.clone(),
                                ..probe.clone()
                            },
                        });
                    }
                }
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

    /// What a box between two points of the screen selects: drawn left
    /// to right, what is wholly inside it; right to left, what it
    /// touches, as KiCad does.
    fn boxed(&self, from: (f64, f64), to: (f64, f64)) -> BTreeSet<Id> {
        let (a, b) = (self.view.to_sheet(from), self.view.to_sheet(to));
        let rect = crate::view::Rect::around([a, b]).expect("two points");
        self.scene.in_box(&rect, to.0 < from.0)
    }

    // ---- what happened ----

    pub fn pointer_down(&mut self, x: f64, y: f64, button: Button, shift: bool) {
        self.pointer_down_with(x, y, button, Held { shift, ctrl: false });
    }

    /// A button went down, with Shift or Ctrl held. With the select tool:
    /// Shift or Ctrl with a press on something takes it out of the
    /// selection if it is in, and puts it in if not; a press on nothing
    /// starts a box, which Shift adds to the selection and Ctrl toggles.
    pub fn pointer_down_with(&mut self, x: f64, y: f64, button: Button, held: Held) {
        let Held { shift, ctrl } = held;
        self.pointer = (x, y);
        self.message = None;
        if button != Button::Left {
            self.panning = Some((x, y));
            self.right = (button == Button::Right).then_some((x, y));
            return;
        }
        match self.tool.clone() {
            Tool::Select => {
                let picked = self
                    .scene
                    .pick(self.view.to_sheet((x, y)), PICK / self.view.zoom);
                match picked {
                    Some(target) if shift || ctrl => {
                        if !self.selection.remove(target.id()) {
                            self.selection.insert(target.id().to_owned());
                        }
                    }
                    Some(target) => {
                        if !self.selection.contains(target.id()) {
                            self.selection = BTreeSet::from([target.id().to_owned()]);
                        }
                        // A button held down while simulating.
                        let module = self.document.module();
                        let button = module.ports.iter().any(|port| {
                            port.id == target.id()
                                && port.dir == Dir::In
                                && port.show == Show::Button
                        });
                        if button && self.values.is_some() {
                            self.held_input = Some(target.id().to_owned());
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
                    // A box, to select what it holds; let go where it
                    // was, a click on nothing.
                    None => {
                        self.state = State::Boxing {
                            from: (x, y),
                            shift,
                            ctrl,
                        };
                    }
                }
            }
            // With shift the tool is kept, to put down another.
            Tool::Place(block) => self.place(&block, shift),
            Tool::Port(dir) => self.place_port(dir, shift),
            // In a state machine the wire tool draws transitions: from
            // the state pressed on to the one the button comes up on, or
            // the next one pressed.
            Tool::Wire if self.is_machine() => {
                let at = self.state_at((x, y));
                match (std::mem::replace(&mut self.state, State::Idle), at) {
                    (State::Linking { from, .. }, Some(to)) => self.link(&from, &to),
                    (_, Some(from)) => {
                        self.state = State::Linking {
                            from,
                            pressed: Some((x, y)),
                        }
                    }
                    (_, None) => {
                        self.message = Some("a transition goes from a state to a state".to_owned());
                    }
                }
            }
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

    /// The pointer has gone off the sheet, until it next moves on it.
    pub fn pointer_away(&mut self) {
        self.away = true;
    }

    pub fn pointer_move(&mut self, x: f64, y: f64) {
        self.away = false;
        if let Some(last) = self.panning {
            self.view.pan(x - last.0, y - last.1);
            self.panning = Some((x, y));
        }
        self.pointer = (x, y);
        let far = |from: (f64, f64)| (x - from.0).hypot(y - from.1) > DRAG;
        if self.right.is_some_and(far) {
            self.right = None;
        }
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
        // The right button pressed and let go where it was gives up what
        // is in hand: a wire being drawn, or else the tool. Dragged, it
        // has moved the sheet and that is all.
        // With the select tool it asks for a menu, for what is under
        // the pointer: that alone is selected, unless it is already.
        if let Some(at) = self.right.take() {
            if matches!(self.state, State::Wiring { .. } | State::Linking { .. }) {
                self.state = State::Idle;
            } else if self.tool != Tool::Select {
                self.set_tool(Tool::Select);
            } else {
                let picked = self
                    .scene
                    .pick(self.view.to_sheet(at), PICK / self.view.zoom);
                match picked {
                    Some(target) if !self.selection.contains(target.id()) => {
                        self.selection = BTreeSet::from([target.id().to_owned()]);
                    }
                    Some(_) => {}
                    None => self.selection.clear(),
                }
                self.state = State::Idle;
                self.menu = Some(at);
            }
            return;
        }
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
            // A press let go where it was. On an input of a module that
            // is being simulated, that is a press of the input.
            // Let go on another state, or dragged back to its own, the
            // transition is made; let go where it began, it waits for a
            // press on the state it goes to.
            State::Linking { from, pressed } => {
                let dragged = pressed.is_some_and(|at| (x - at.0).hypot(y - at.1) > DRAG);
                match self.state_at((x, y)) {
                    Some(to) if dragged || to != from => self.link(&from, &to),
                    _ if dragged => {}
                    _ => {
                        self.state = State::Linking {
                            from,
                            pressed: None,
                        }
                    }
                }
            }
            State::Boxing { from, shift, ctrl } => {
                if (x - from.0).hypot(y - from.1) <= DRAG {
                    // A click on nothing: nothing selected, unless held.
                    if !shift && !ctrl {
                        self.selection.clear();
                    }
                } else {
                    let found = self.boxed(from, (x, y));
                    if ctrl {
                        for id in found {
                            if !self.selection.remove(&id) {
                                self.selection.insert(id);
                            }
                        }
                    } else if shift {
                        self.selection.extend(found);
                    } else {
                        self.selection = found;
                    }
                }
            }
            State::Pressed { .. } => {
                let module = self.document.module();
                let mut selected = self.selection.iter();
                if let (Some(id), None, true) =
                    (selected.next(), selected.next(), self.values.is_some())
                    && module.ports.iter().any(|port| {
                        // A button is held, not pressed.
                        port.id == *id && port.dir == Dir::In && port.show != Show::Button
                    })
                {
                    self.pressed_input = Some(id.clone());
                }
            }
            State::Idle => {}
        }
    }

    /// A key. Returns whether it meant anything here.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        let wiring = matches!(self.state, State::Wiring { .. } | State::Linking { .. });
        self.message = None;
        match (key, ctrl) {
            ("z", true) | ("Z", true) if !shift => {
                self.undo();
            }
            ("z", true) | ("Z", true) | ("y", true) => {
                self.redo();
            }
            ("a", true) | ("A", true) => {
                self.state = State::Idle;
                self.set_tool(Tool::Select);
                self.selection = self.scene.ids();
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
            ("Enter", _) if matches!(self.state, State::Wiring { .. }) => {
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
            ("p" | "P", _) => self.toggle_probe(),
            ("w" | "W", _) => self.set_tool(Tool::Wire),
            ("s" | "S" | "v" | "V", _) => self.set_tool(Tool::Select),
            ("f" | "F", _) => self.fit(),
            // The selection moved a grid step, or ten with Shift.
            ("ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown", _)
                if !self.selection.is_empty()
                    && self.tool == Tool::Select
                    && matches!(self.state, State::Idle) =>
            {
                let step = if shift { 10 } else { 1 };
                let by = match key {
                    "ArrowLeft" => (-step, 0),
                    "ArrowRight" => (step, 0),
                    "ArrowUp" => (0, -step),
                    _ => (0, step),
                };
                self.move_selection(by);
            }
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
                Tool::Port(Dir::In) => "port:in".to_owned(),
                Tool::Port(Dir::Out) => "port:out".to_owned(),
                Tool::Port(Dir::InOut) => "port:inout".to_owned(),
            },
            selection: self.selection.iter().cloned().collect(),
            hover,
            message: self.message.clone(),
            wiring: matches!(self.state, State::Wiring { .. } | State::Linking { .. }),
            can_undo: self.document.can_undo(),
            can_redo: self.document.can_redo(),
        }
    }

    /// While simulating, what the wire at a point of the screen carries:
    /// its net's ID and name, and its bits, the most significant first.
    /// `None` off the wires, and while not simulating.
    pub fn carried_at(&self, x: f64, y: f64) -> Option<(Id, String, String)> {
        let values = self.values.as_ref()?;
        let sheet = self.view.to_sheet((x, y));
        let (_, net) = self.scene.wire_near(sheet, PICK / self.view.zoom)?;
        let bits = values.bits.get(net)?;
        let module = self.document.module();
        let name = module
            .ports
            .iter()
            .find(|port| port.id == net)
            .map(|port| port.name.clone())
            .or_else(|| {
                let found = module.nets.iter().find(|each| each.id == net);
                found.map(|each| each.name.clone())
            })
            .unwrap_or_else(|| net.to_owned());
        Some((net.to_owned(), name, bits.clone()))
    }

    /// The module as a picture to keep: all of it, `zoom` pixels to a grid
    /// unit, with a margin, and nothing of the editing (grid, selection,
    /// what the pointer would do) nor of a run. The display list, and the
    /// picture's size in pixels; `None` for a module with nothing in it.
    pub fn picture(&self, zoom: f64) -> Option<(Vec<Item>, (f64, f64))> {
        const MARGIN: f64 = 2.0;
        let bounds = self.scene.bounds()?;
        let view = View {
            origin: (bounds.x0 - MARGIN, bounds.y0 - MARGIN),
            zoom,
            size: (
                ((bounds.x1 - bounds.x0 + 2.0 * MARGIN) * zoom).ceil(),
                ((bounds.y1 - bounds.y0 + 2.0 * MARGIN) * zoom).ceil(),
            ),
        };
        let items = self
            .scene
            .draw_with(&view, None)
            .into_iter()
            .filter(|item| !matches!(item, Item::Grid { .. }))
            .collect();
        Some((items, view.size))
    }

    /// The display list: the module, and over it the selection and
    /// whatever the gesture in hand would make.
    pub fn items(&self) -> Vec<Item> {
        let mut items = self.scene.draw_with(&self.view, self.values.as_ref());
        let view = &self.view;
        let selected = |id: &str| self.selection.contains(id);
        self.scene
            .outline(view, &selected, (0, 0), Style::Selected, &mut items);
        // A net is drawn as several wires, one to each pin it reaches: a
        // wire selected lights the others of its net too, so that all it
        // connects is seen. So does a port selected: its net is the port's,
        // drawn by every wire that leaves it.
        let module = self.document.module();
        let wires = &module.geometry.wires;
        let nets: Vec<&Id> = wires
            .iter()
            .filter(|wire| selected(&wire.id))
            .map(|wire| &wire.net)
            .chain(
                module
                    .ports
                    .iter()
                    .filter(|port| selected(&port.id))
                    .map(|port| &port.id),
            )
            .collect();
        if !nets.is_empty() {
            let joined: BTreeSet<&str> = wires
                .iter()
                .filter(|wire| nets.contains(&&wire.net) && !selected(&wire.id))
                .map(|wire| wire.id.as_str())
                .collect();
            let lit = |id: &str| joined.contains(id);
            if self.values.is_some() {
                // While simulating, wide and underneath: the colors of
                // what the wires carry stay on top.
                let mut under = Vec::new();
                self.scene
                    .outline(view, &lit, (0, 0), Style::Joined, &mut under);
                items.splice(0..0, under);
            } else {
                // As the wire selected is drawn: the whole net looks as
                // one thing.
                self.scene
                    .outline(view, &lit, (0, 0), Style::Selected, &mut items);
            }
            // A dot at each end of every wire of the net: every pin it
            // reaches is seen, as on the wire selected.
            for wire in wires.iter().filter(|wire| lit(&wire.id)) {
                for point in [wire.path.first(), wire.path.last()].into_iter().flatten() {
                    items.push(Item::Marker {
                        at: view.to_screen((f64::from(point.0), f64::from(point.1))),
                        radius: 3.0,
                        style: Style::Selected,
                    });
                }
            }
        }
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
            // The box, and what it would select: drawn left to right
            // solid, for what is wholly in it; right to left dashed, for
            // what it touches.
            State::Boxing { from, .. } => {
                let to = self.pointer;
                if (to.0 - from.0).hypot(to.1 - from.1) > DRAG {
                    let found = self.boxed(*from, to);
                    let picked = |id: &str| found.contains(id);
                    self.scene
                        .outline(view, &picked, (0, 0), Style::Hover, &mut items);
                    items.push(Item::Rect {
                        x: from.0.min(to.0),
                        y: from.1.min(to.1),
                        width: (to.0 - from.0).abs(),
                        height: (to.1 - from.1).abs(),
                        style: if to.0 >= from.0 {
                            Style::Selected
                        } else {
                            Style::Preview
                        },
                    });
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
            // A state: a ring where it would go.
            Tool::Place(block) if !self.away && block == "state" => {
                let at = self.grid(self.pointer);
                items.push(Item::Circle {
                    at: screen(at),
                    radius: crate::draw::STATE_RADIUS * self.view.zoom,
                    style: Style::Preview,
                });
            }
            Tool::Place(block) if !self.away => {
                let (of, params) = Self::placed_as(block);
                let ghost = Instance {
                    id: Id::new(),
                    name: String::new(),
                    of,
                    params,
                    conn: BTreeMap::new(),
                    note: String::new(),
                };
                if let Some(symbol) = self.parts.symbol_of(&ghost) {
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
            // A transition being drawn: a line from its state to the
            // pointer, and the state a press would end it on.
            Tool::Wire if self.is_machine() => {
                let fsm = self.document.module().fsm.as_ref().expect("a machine");
                if let State::Linking { from, .. } = &self.state
                    && let Some(state) = fsm.state(from)
                {
                    items.push(Item::Line {
                        from: screen((state.x, state.y)),
                        to: self.pointer,
                        style: Style::Preview,
                    });
                }
                if let Some(state) = self.state_at(self.pointer).and_then(|id| fsm.state(&id)) {
                    items.push(Item::Circle {
                        at: screen((state.x, state.y)),
                        radius: (crate::draw::STATE_RADIUS + 0.2) * self.view.zoom,
                        style: Style::Hover,
                    });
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
            Tool::Port(_) if !self.away => {
                items.push(Item::Marker {
                    at: screen(self.grid(self.pointer)),
                    radius: 4.0,
                    style: Style::Preview,
                });
            }
            // Off the sheet, nothing in hand is drawn.
            Tool::Select | Tool::Place(_) | Tool::Port(_) => {}
        }
        items
    }

    // ---- probes ----

    /// The port or net that the one thing selected is, or is a wire of.
    /// The port or net that what is selected is: one wire or port, or
    /// several wires of one net, with its port if it is a port's.
    pub fn selected_signal(&self) -> Option<Id> {
        let module = self.document.module();
        let signal_of = |id: &Id| {
            let wire = module.geometry.wires.iter().find(|wire| wire.id == *id);
            let port = module.ports.iter().find(|port| port.id == *id);
            wire.map(|wire| wire.net.clone())
                .or(port.map(|port| port.id.clone()))
        };
        let mut signals = self.selection.iter().map(signal_of);
        let first = signals.next()??;
        signals
            .all(|signal| signal.as_ref() == Some(&first))
            .then_some(first)
    }

    /// The ports and nets that have a wire or a port selected, each
    /// once, with a point on each to join it at: the end furthest right
    /// of its selected wires, or the port. In order down the sheet.
    fn selected_signals(&self) -> Vec<(Id, Point)> {
        let module = self.document.module();
        let mut found: BTreeMap<Id, Point> = BTreeMap::new();
        let mut note = |signal: &Id, at: Point| {
            let best = found.entry(signal.clone()).or_insert(at);
            if at.0 > best.0 {
                *best = at;
            }
        };
        for id in &self.selection {
            if let Some(wire) = module.geometry.wires.iter().find(|wire| wire.id == *id) {
                for end in [wire.path.first(), wire.path.last()].into_iter().flatten() {
                    note(&wire.net, *end);
                }
            } else if let Some(place) = module.geometry.places.iter().find(|place| place.of == *id)
                && module.ports.iter().any(|port| port.id == *id)
            {
                note(id, (place.x, place.y));
            }
        }
        let mut signals: Vec<(Id, Point)> = found.into_iter().collect();
        signals.sort_by_key(|(_, at)| (at.1, at.0));
        signals
    }

    /// Applies the first of some groups of commands that is not
    /// refused: the fullest is given first, and plainer ones after it.
    /// Returns which was applied.
    fn apply_first(&mut self, groups: Vec<Vec<Command>>) -> Option<usize> {
        for (number, group) in groups.iter().enumerate() {
            if self.document.apply(group, &self.parts).is_ok() {
                self.message = None;
                self.changed();
                return Some(number);
            }
        }
        None
    }

    /// Puts a tap on a port or net: a `slice` that takes the bits of
    /// `range`, written as `7:4` or as `3` for one bit, with a new net
    /// on its output. It is put down near the bus, joined to it where a
    /// plain wire can be drawn, and left selected.
    fn tap(&mut self, signal: &str, range: &str) -> bool {
        let text = range.trim().trim_start_matches('[').trim_end_matches(']');
        let bits = |text: &str| text.trim().parse::<u64>().ok();
        let parsed = match text.split_once(':') {
            Some((high, low)) => bits(high).zip(bits(low)),
            None => bits(text).map(|bit| (bit, bit)),
        };
        let Some((high, low)) = parsed.filter(|(high, low)| high >= low) else {
            self.message = Some(format!(
                "`{range}` is not a range of bits: write it as 7:4, or as 3 for one bit"
            ));
            return false;
        };
        let module = self.document.module();
        let Some(width) = module.signal_width(signal) else {
            self.message = Some(format!("there is no port or net `{signal}`"));
            return false;
        };
        let name = self.signal_name(signal);
        if let Ok(wide) = width.eval(&self.params())
            && high >= wide
        {
            self.message = Some(format!(
                "bits {high} to {low} are past the end of `{name}`, which is {wide} bits wide"
            ));
            return false;
        }
        // Where the bus is: a point of the wire of it that starts
        // highest and furthest left, so that a second tap finds the
        // wire the first did; or its port.
        let wires = module.geometry.wires.iter();
        let wire = wires
            .filter(|wire| wire.net == signal)
            .min_by_key(|wire| wire.path.first().map(|at| (at.1, at.0)));
        let on_wire = wire.and_then(|wire| {
            let (a, b) = (*wire.path.first()?, *wire.path.get(1)?);
            // A grid point of its first stretch, off the end if it can be.
            let step = |from: i32, to: i32| from + (to - from).signum();
            Some((step(a.0, b.0), step(a.1, b.1)))
        });
        let port = module
            .geometry
            .places
            .iter()
            .find(|place| place.of == signal);
        let Some(from) = on_wire.or(port.map(|place| (place.x, place.y))) else {
            self.message = Some(format!("`{name}` is not on the sheet to put a tap on"));
            return false;
        };
        let taken: Vec<&str> = module
            .ports
            .iter()
            .map(|port| port.name.as_str())
            .chain(module.nets.iter().map(|net| net.name.as_str()))
            .collect();
        let stem = match high == low {
            true => format!("{name}_{low}"),
            false => format!("{name}_{high}_{low}"),
        };
        let net_name = match taken.contains(&stem.as_str()) {
            false => stem,
            true => Self::new_name(&format!("{stem}_"), taken.into_iter()),
        };
        let instance_name = Self::instance_name(
            "slice",
            module.instances.iter().map(|each| each.name.as_str()),
        );
        // Rows where nothing is put down already.
        let places = &module.geometry.places;
        let free = |row: &i32| {
            let at = (from.0 + 2, from.1 + 2 + 3 * row);
            let near = |place: &crate::model::Place| {
                (place.x - at.0).abs() < 6 && (place.y - at.1).abs() < 3
            };
            !places.iter().any(near)
        };
        let rows: Vec<i32> = (0..40).filter(free).take(8).collect();
        let instance = self.new_id('u', &[]);
        let net = self.new_id('n', &[]);
        let wire_in = self.new_id('w', &[]);
        let wire_out = self.new_id('w', std::slice::from_ref(&wire_in));
        let taps = high - low + 1;
        // Below the bus and a little along, and further down while
        // something is in the way; then without its wires.
        let group = |row: i32, wires: bool| {
            let at = (from.0 + 2, from.1 + 2 + 3 * row);
            let mut group = vec![
                Command::AddNet {
                    net: Net {
                        id: net.clone(),
                        name: net_name.clone(),
                        width: Expr::Int(taps),
                        note: String::new(),
                    },
                },
                Command::AddInstance {
                    instance: Instance {
                        id: instance.clone(),
                        name: instance_name.clone(),
                        of: "slice".to_owned(),
                        params: BTreeMap::from([
                            ("IN_WIDTH".to_owned(), width.clone()),
                            ("OFFSET".to_owned(), Expr::Int(low)),
                            ("WIDTH".to_owned(), Expr::Int(taps)),
                        ]),
                        conn: BTreeMap::from([
                            ("A".to_owned(), signal.to_owned()),
                            ("Y".to_owned(), net.clone()),
                        ]),
                        note: String::new(),
                    },
                },
                Command::SetPlace {
                    of: instance.clone(),
                    place: Some((at.0, at.1, 0)),
                },
            ];
            if wires {
                group.push(Command::AddWire {
                    wire: Wire {
                        id: wire_in.clone(),
                        net: signal.to_owned(),
                        path: vec![from, (from.0, at.1 + 1), (at.0, at.1 + 1)],
                        hand: false,
                    },
                });
                // A short wire out, to take on from.
                group.push(Command::AddWire {
                    wire: Wire {
                        id: wire_out.clone(),
                        net: net.clone(),
                        path: vec![(at.0 + 4, at.1 + 1), (at.0 + 6, at.1 + 1)],
                        hand: false,
                    },
                });
            }
            group
        };
        let mut groups: Vec<Vec<Command>> = rows.iter().map(|row| group(*row, true)).collect();
        groups.push(group(rows.first().copied().unwrap_or(0), false));
        match self.apply_first(groups) {
            Some(_) => {
                self.selection = BTreeSet::from([instance]);
                true
            }
            None => {
                self.message = Some(format!("a tap could not be put on `{name}`"));
                false
            }
        }
    }

    /// Joins the nets that have wires or ports selected into a bus of
    /// this name: the one highest on the sheet is its upper bits, and
    /// so on down. One `join`, with as many inputs as there are nets.
    fn join(&mut self, name: &str) -> bool {
        let name = name.trim();
        let signals = self.selected_signals();
        if signals.len() < 2 {
            self.message = Some("select wires of two nets or more to join".to_owned());
            return false;
        }
        let mut chars = name.chars();
        let named = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !named {
            self.message = Some(format!(
                "`{name}` cannot name a bus: letters, digits and `_`, not starting with a digit"
            ));
            return false;
        }
        let module = self.document.module();
        let names: Vec<String> = module
            .ports
            .iter()
            .map(|port| port.name.clone())
            .chain(module.nets.iter().map(|net| net.name.clone()))
            .collect();
        if names.iter().any(|each| each == name) {
            self.message = Some(format!("there is already a port or net `{name}`"));
            return false;
        }
        let widths: BTreeMap<Id, Expr> = signals
            .iter()
            .map(|(id, _)| {
                let width = module.signal_width(id);
                (id.clone(), width.unwrap_or(Expr::Int(1)))
            })
            .collect();
        let width_of = |id: &str| widths[id].clone();
        let sum = |a: &Expr, b: &Expr| match (a, b) {
            (Expr::Int(a), Expr::Int(b)) => Expr::Int(a + b),
            _ => Expr::Add(Box::new(a.clone()), Box::new(b.clone())),
        };
        if signals.len() > 8 {
            self.message = Some(format!(
                "a `join` takes up to 8, and {} are selected: join some of them first",
                signals.len()
            ));
            return false;
        }
        let instance_name = Self::instance_name(
            "join",
            module.instances.iter().map(|each| each.name.as_str()),
        );
        // To the right of what is joined, its first pin level with the
        // highest of them.
        let right = signals.iter().map(|(_, at)| at.0).max().unwrap_or(0);
        let top = signals.iter().map(|(_, at)| at.1).min().unwrap_or(0);
        let count = signals.len();
        // One joiner, as many inputs as there are nets: the highest on
        // the sheet is its first input, the upper bits. Its own ID, its
        // net's, and a wire for each input and one out.
        let mut made: Vec<Id> = Vec::new();
        let kinds = ['u', 'n']
            .into_iter()
            .chain(std::iter::repeat_n('w', count + 1));
        for kind in kinds {
            let id = self.new_id(kind, &made);
            made.push(id);
        }
        let (instance, net) = (made[0].clone(), made[1].clone());
        let total = signals
            .iter()
            .map(|(id, _)| width_of(id))
            .reduce(|a, b| sum(&a, &b))
            .expect("two or more");
        let letters = &crate::library::LETTERS[..count];
        let mut params = BTreeMap::new();
        if count != 2 {
            params.insert("INPUTS".to_owned(), Expr::Int(count as u64));
        }
        let mut conn = BTreeMap::from([("Y".to_owned(), net.clone())]);
        for ((signal, _), (letter, width)) in signals
            .iter()
            .zip(letters.iter().zip(crate::library::JOIN_WIDTHS))
        {
            params.insert(width.to_owned(), width_of(signal));
            conn.insert((*letter).to_owned(), signal.clone());
        }
        // Everything to do, with the joiner `along` to the right of
        // where the wires end, with wires to it or without.
        let build = |along: i32, wires: bool| -> Vec<Command> {
            let at = (right + along, top - 1);
            let mut group = vec![
                Command::AddNet {
                    net: Net {
                        id: net.clone(),
                        name: name.to_owned(),
                        width: total.clone(),
                        note: String::new(),
                    },
                },
                Command::AddInstance {
                    instance: Instance {
                        id: instance.clone(),
                        name: instance_name.clone(),
                        of: "join".to_owned(),
                        params: params.clone(),
                        conn: conn.clone(),
                        note: String::new(),
                    },
                },
                Command::SetPlace {
                    of: instance.clone(),
                    place: Some((at.0, at.1, 0)),
                },
            ];
            if !wires {
                return group;
            }
            // A wire to each pin from where its net was picked up:
            // along, up or down in a column of its own clear of the
            // pins, then in. And a short one out.
            for (row, (signal, from)) in signals.iter().enumerate() {
                let to = (at.0, at.1 + 1 + row as i32);
                let turn = to.0 - 2 - row as i32;
                let mut path = vec![*from, (turn, from.1), (turn, to.1), to];
                path.dedup();
                if path.len() >= 2 {
                    group.push(Command::AddWire {
                        wire: Wire {
                            id: made[2 + row].clone(),
                            net: signal.clone(),
                            path,
                            hand: false,
                        },
                    });
                }
            }
            group.push(Command::AddWire {
                wire: Wire {
                    id: made[2 + count].clone(),
                    net: net.clone(),
                    path: vec![(at.0 + 4, at.1 + 1), (at.0 + 6, at.1 + 1)],
                    hand: false,
                },
            });
            group
        };
        // Nearest first, with its wires; further along where something
        // is in the way; and at the last without wires.
        let tries = [
            4 + count as i32,
            10 + count as i32,
            16 + count as i32,
            26,
            36,
        ];
        let mut groups: Vec<Vec<Command>> = tries.iter().map(|along| build(*along, true)).collect();
        groups.extend(tries.iter().map(|along| build(*along, false)));
        let last = instance.clone();
        match self.apply_first(groups) {
            Some(_) => {
                self.selection = BTreeSet::from([last]);
                true
            }
            None => {
                self.message = Some("the wires could not be joined".to_owned());
                false
            }
        }
    }

    /// Selects a port or net: every wire of it, and the port if it is
    /// one. This is how a row of the waveform shows on the sheet.
    pub fn select_signal(&mut self, signal: &str) {
        let module = self.document.module();
        let wires = module.geometry.wires.iter();
        let mut selection: BTreeSet<Id> = wires
            .filter(|wire| wire.net == signal)
            .map(|wire| wire.id.clone())
            .collect();
        if module.ports.iter().any(|port| port.id == signal) {
            selection.insert(signal.to_owned());
        }
        self.set_tool(Tool::Select);
        self.selection = selection;
    }

    /// Puts a probe on the port or net selected, or takes it off.
    fn toggle_probe(&mut self) {
        let Some(signal) = self.selected_signal() else {
            self.message = Some("select a wire or a port to probe".to_owned());
            return;
        };
        let now = self.properties();
        let on = now
            .fields
            .iter()
            .any(|field| field.key == "probe" && field.value != "none");
        let radix = self.first_radix(&signal);
        self.set(&signal, "probe", if on { "none" } else { radix });
    }

    /// How a new probe of a port or net writes its value: the name of
    /// the operation, for what chooses an `alu`'s; hex for the rest.
    pub fn first_radix(&self, signal: &str) -> &'static str {
        let instances = &self.document.module().instances;
        let chooses = instances.iter().any(|instance| {
            instance.of == "alu" && instance.conn.get("OP").is_some_and(|on| on == signal)
        });
        match (chooses, signal == crate::fsm::STATE) {
            (true, _) => "operation",
            (_, true) => "state",
            _ => "hex",
        }
    }

    /// Applies commands from outside as one step: the waveform moves,
    /// removes and rewrites probes this way. If they are refused, says
    /// why in the message and returns false.
    pub fn run(&mut self, group: &[Command]) -> bool {
        self.message = None;
        self.apply(group)
    }

    // ---- properties and problems ----

    /// What can be read and set about what is selected, or about the
    /// module when nothing is.
    pub fn properties(&self) -> Properties {
        let module = self.document.module();
        let text = |key: &str, label: &str, value: &str| Field {
            key: key.to_owned(),
            label: label.to_owned(),
            value: value.to_owned(),
            ..Field::default()
        };
        let fixed = |label: &str, value: &str| Field {
            label: label.to_owned(),
            value: value.to_owned(),
            fixed: true,
            ..Field::default()
        };
        let port_fields = |port: &Port| {
            let dir = match port.dir {
                Dir::In => "in",
                Dir::Out => "out",
                Dir::InOut => "inout",
            };
            let mut fields = vec![
                text("name", "name", &port.name),
                Field {
                    choices: vec!["in".into(), "out".into(), "inout".into()],
                    ..text("dir", "direction", dir)
                },
                text("width", "width", &port.width.to_string()),
                // Where its pin is on the module's symbol: which of the
                // ports it is, counted from the first, and which side.
                Field {
                    hint: format!("1 to {}", module.ports.len()),
                    ..text(
                        "place",
                        "place among the ports",
                        &module
                            .ports
                            .iter()
                            .position(|each| each.id == port.id)
                            .map_or(String::new(), |place| (place + 1).to_string()),
                    )
                },
                Field {
                    choices: vec!["auto".into(), "left".into(), "right".into()],
                    ..text(
                        "side",
                        "side of the symbol",
                        match port.side {
                            Side::Auto => "auto",
                            Side::Left => "left",
                            Side::Right => "right",
                        },
                    )
                },
                // How it is drawn and pressed while simulating: the ways
                // there are for its direction and width.
                Field {
                    choices: Show::for_port(port.dir, plain_width(module, port))
                        .into_iter()
                        .map(|show| show.name().to_owned())
                        .collect(),
                    ..text("show", "shown as", port.show.name())
                },
            ];
            fields.push(text("note", "note", &port.note));
            // An input's value when the simulation starts, if not 0.
            if port.dir == Dir::In {
                let start = port.start.map_or(String::new(), |value| value.to_string());
                fields.push(text("start", "value at the start", &start));
            }
            fields
        };
        // Whether it is in the waveform, and how its value is written.
        let probe_field = |id: &str| {
            let own = module.probes.iter().filter(|probe| probe.is_own());
            let probe = { own }.find(|probe| probe.of == id);
            // An ALU's operation is a choice for four bits, or for a probe
            // that is that already.
            let width = module
                .signal_width(id)
                .and_then(|width| width.eval(&module.default_params()).ok());
            let operation = width == Some(4) || probe.is_some_and(|probe| probe.radix == Radix::Op);
            // A state's name, for the state of a machine alone.
            let state = id == crate::fsm::STATE;
            // The module's sets of names for values as wide as it.
            let sets = module
                .names
                .iter()
                .filter(|set| Some(set.width) == width)
                .map(|set| set.name.clone());
            let shown = probe.map_or("none".to_owned(), |probe| match &probe.names {
                Some(set) => set.clone(),
                None => radix_name(probe.radix).to_owned(),
            });
            Field {
                choices: RADIXES
                    .iter()
                    .filter(|(_, radix)| *radix != Some(Radix::Op) || operation)
                    .filter(|(_, radix)| (*radix == Some(Radix::State)) <= state)
                    .map(|(name, _)| (*name).to_owned())
                    .chain(sets)
                    .collect(),
                ..text("probe", "probe", &shown)
            }
        };
        // A width that is in terms of the parameters, worked out: for
        // the instance the module is looked at as, or with its defaults.
        let params = self.params();
        let width_here = |width: &Expr| match (width, width.eval(&params)) {
            (Expr::Int(_), _) | (_, Err(_)) => None,
            (_, Ok(bits)) => Some(fixed(
                match self.context {
                    Some(_) => "width here",
                    None => "width by default",
                },
                &bits.to_string(),
            )),
        };
        // Some of the bits of a bus are taken by a tap: offered for what
        // is, or may be, more than a bit wide.
        let tap_field = |width: &Expr| {
            (width.eval(&params) != Ok(1)).then(|| Field {
                hint: "as 7:4, or 3".to_owned(),
                ..text("tap", "tap bits", "")
            })
        };
        let signal = |id: &str| -> Properties {
            if let Some(port) = module.ports.iter().find(|port| port.id == id) {
                let mut fields = port_fields(port);
                fields.extend(width_here(&port.width));
                fields.push(probe_field(id));
                fields.extend(tap_field(&port.width));
                return Properties {
                    title: format!("port {}", port.name),
                    id: port.id.clone(),
                    fields,
                    links: self.links(id),
                    wires: self.wire_count(id),
                };
            }
            match module.nets.iter().find(|net| net.id == id) {
                Some(net) => Properties {
                    title: format!("net {}", net.name),
                    id: net.id.clone(),
                    links: self.links(id),
                    wires: self.wire_count(id),
                    fields: [
                        Some(text("name", "name", &net.name)),
                        Some(text("width", "width", &net.width.to_string())),
                        width_here(&net.width),
                        Some(text("note", "note", &net.note)),
                        Some(probe_field(id)),
                        tap_field(&net.width),
                    ]
                    .into_iter()
                    .flatten()
                    .collect(),
                },
                None => Properties::default(),
            }
        };

        let mut selected = self.selection.iter();
        // Of a state machine: a state, a transition.
        if let (Some(id), None, Some(fsm)) = (
            selected.clone().next(),
            selected.clone().nth(1),
            &module.fsm,
        ) {
            if let Some(state) = fsm.state(id) {
                let mut fields = crate::fsm_edit::state_fields(module, state);
                // Where it stays, and what it is the same as.
                if let Some(analysis) = self.analysis() {
                    let stays = match analysis.stays.get(id) {
                        Some((count, first)) => {
                            format!("{first}, and {} of {} ways in all", count, analysis.ways)
                        }
                        None if fsm.out_of(id).next().is_some() => "never".to_owned(),
                        None => "always".to_owned(),
                    };
                    fields.push(Field {
                        label: "stays when".to_owned(),
                        value: stays,
                        fixed: true,
                        ..Field::default()
                    });
                    if let Some(group) = analysis.same.iter().find(|group| group.contains(id)) {
                        let mut choices = vec![String::new()];
                        choices.extend(
                            group
                                .iter()
                                .filter(|other| *other != id)
                                .filter_map(|other| fsm.state(other))
                                .map(|other| other.name.clone()),
                        );
                        fields.push(Field {
                            key: "merge".to_owned(),
                            label: "merge into".to_owned(),
                            hint: "a state that is the same".to_owned(),
                            choices,
                            ..Field::default()
                        });
                    }
                }
                return Properties {
                    title: format!("state {}", state.name),
                    id: id.clone(),
                    fields,
                    ..Properties::default()
                };
            }
            if let Some(transition) = fsm.transitions.iter().find(|each| each.id == *id) {
                let name = |id: &str| {
                    fsm.state(id)
                        .map_or(id.to_owned(), |state| state.name.clone())
                };
                return Properties {
                    title: format!(
                        "transition {} to {}",
                        name(&transition.from),
                        name(&transition.to)
                    ),
                    id: id.clone(),
                    fields: crate::fsm_edit::transition_fields(module, transition),
                    ..Properties::default()
                };
            }
        }
        let (Some(id), None) = (selected.next(), selected.next()) else {
            // Several wires of one net are that net.
            if let Some(id) = self.selected_signal() {
                return signal(&id);
            }
            if !self.selection.is_empty() {
                // Wires of two nets or more can be joined into a bus.
                let joined = (self.selected_signals().len() >= 2).then(|| Field {
                    hint: "the upper bits at the top".to_owned(),
                    ..text("join", "join into a bus named", "")
                });
                return Properties {
                    title: format!("{} selected", self.selection.len()),
                    fields: joined.into_iter().collect(),
                    ..Properties::default()
                };
            }
            let mut fields = vec![
                text("note", "note", &module.note),
                Field {
                    hint: "as mode[2]: 0 typed, 1 counted; another[3]: …".to_owned(),
                    ..text("names", "names for values", &names_text(&module.names))
                },
            ];
            for param in &module.params {
                fields.push(Field {
                    hint: "empty removes it".to_owned(),
                    ..text(
                        &format!("default:{}", param.name),
                        &param.name,
                        &param.default.to_string(),
                    )
                });
            }
            fields.push(Field {
                hint: "name".to_owned(),
                ..text("new-param", "new parameter", "")
            });
            // A state machine's own: its clock, reset, start, encoding
            // and defaults.
            fields.extend(crate::fsm_edit::machine_fields(module));
            return Properties {
                title: format!("module {}", module.name),
                id: Id::new(),
                fields,
                ..Properties::default()
            };
        };
        if let Some(wire) = module.geometry.wires.iter().find(|wire| wire.id == *id) {
            return signal(&wire.net);
        }
        if let Some(instance) = module.instances.iter().find(|each| each.id == *id) {
            let mut fields = vec![
                text("name", "name", &instance.name),
                fixed("of", &instance.of),
            ];
            let part = self.parts.part_of(instance);
            for (name, default) in part.iter().flat_map(|part| &part.params) {
                let value = instance.params.get(name).map(Expr::to_string);
                // A choice is shown by the name of what it is, while it
                // is a plain number.
                let chosen = match instance.params.get(name) {
                    None => Some(default),
                    Some(value @ Expr::Int(_)) => Some(value),
                    Some(_) => None,
                };
                let named = crate::library::choices(name).filter(|_| self.is_block(instance));
                if let (Some(names), Some(Expr::Int(chosen))) = (named, chosen)
                    && let Some(shown) = names.get(*chosen as usize)
                {
                    {
                        fields.push(Field {
                            choices: names.iter().map(|name| (*name).to_owned()).collect(),
                            ..text(&format!("param:{name}"), name, shown)
                        });
                        continue;
                    }
                }
                fields.push(Field {
                    hint: default.to_string(),
                    ..text(
                        &format!("param:{name}"),
                        name,
                        value.as_deref().unwrap_or(""),
                    )
                });
            }
            fields.push(text("note", "note", &instance.note));
            for (pin, ..) in part.iter().flat_map(|part| &part.pins) {
                // What each pin is on, by name. It can be put on another
                // port or net by its name, or on nothing.
                let on = instance.conn.get(pin).map(|id| self.signal_name(id));
                fields.push(Field {
                    hint: "not connected".to_owned(),
                    ..text(&format!("pin:{pin}"), pin, on.as_deref().unwrap_or(""))
                });
            }
            return Properties {
                title: format!("instance {}", instance.name),
                id: instance.id.clone(),
                fields,
                ..Properties::default()
            };
        }
        signal(id)
    }

    /// The pins a port or net is on: the module's port it is, if it is
    /// one, and the instances' pins connected to it. What drives it
    /// comes first, then what both drives and takes it, then what takes
    /// it; each in the order the module has them.
    pub fn links(&self, signal: &str) -> Vec<Link> {
        let module = self.document.module();
        let mut links = Vec::new();
        if let Some(port) = module.ports.iter().find(|port| port.id == signal) {
            // Seen from inside: an input drives what it is on.
            let (role, word) = match port.dir {
                Dir::In => (Role::Drives, "input"),
                Dir::Out => (Role::Takes, "output"),
                Dir::InOut => (Role::Both, "inout"),
            };
            links.push(Link {
                role,
                text: format!("{word} {}", port.name),
                id: port.id.clone(),
            });
        }
        for instance in &module.instances {
            let part = self.parts.part_of(instance);
            for (pin, on) in &instance.conn {
                if on != signal {
                    continue;
                }
                let dir = part
                    .iter()
                    .flat_map(|part| &part.pins)
                    .find(|(name, ..)| name == pin)
                    .map(|(_, dir, ..)| *dir);
                let role = match dir {
                    Some(Dir::Out) => Role::Drives,
                    Some(Dir::InOut) => Role::Both,
                    // A pin it does not have is taken as one that takes.
                    _ => Role::Takes,
                };
                links.push(Link {
                    role,
                    text: format!("{}.{pin}", instance.name),
                    id: instance.id.clone(),
                });
            }
        }
        links.sort_by_key(|link| link.role);
        links
    }

    /// How many wires a port or net is drawn as.
    fn wire_count(&self, signal: &str) -> usize {
        let wires = &self.document.module().geometry.wires;
        wires.iter().filter(|wire| wire.net == signal).count()
    }

    /// Selects an instance or port by its ID and brings it to the middle
    /// of the canvas: a link of the properties followed.
    pub fn go_to(&mut self, id: &str) {
        self.set_tool(Tool::Select);
        self.select(id);
        let places = &self.document.module().geometry.places;
        if let Some(place) = places.iter().find(|place| place.of == id) {
            let at = (place.x, place.y);
            self.show(at);
        }
    }

    /// True if the instance is of a block of the library, and not of a
    /// module of the project that has the same name.
    fn is_block(&self, instance: &Instance) -> bool {
        crate::library::block(&instance.of).is_some()
    }

    /// The value to give a parameter of an instance for what was typed:
    /// an expression, or nothing for its default. For a block of the
    /// library whose pins follow from the parameter, it is refused,
    /// with why, if a pin that would go is connected; and the number of
    /// inputs or outputs of a block that has as many as it is told is a
    /// plain number it may have.
    fn param_as(&self, id: &str, name: &str, typed: &str) -> Result<Option<Expr>, String> {
        // The name of a choice is not an expression.
        let named = crate::library::choices(name)
            .and_then(|names| names.iter().position(|each| *each == typed));
        let parsed = match (typed, named) {
            ("", _) => None,
            (_, Some(number)) => Some(Expr::Int(number as u64)),
            (typed, None) => Some(Expr::parse(typed).map_err(|error| error.to_string())?),
        };
        let instances = &self.document.module().instances;
        let instance = instances.iter().find(|each| each.id == id);
        let block = instance.and_then(|instance| crate::library::block(&instance.of));
        let (Some(instance), Some(block)) = (instance, block) else {
            return Ok(parsed);
        };
        let mut value = parsed;
        // A choice by its name is kept as nothing when it is the
        // default.
        if let Some(number) = named {
            let default = block.params.iter().find(|(each, _)| *each == name);
            if default.is_some_and(|(_, value)| *value == number as u64) {
                value = None;
            }
        }
        let counted = block.many.filter(|(param, ..)| *param == name);
        if let Some((_, least, most)) = counted {
            let what = if name == "OUTPUTS" {
                "outputs"
            } else {
                "inputs"
            };
            let count = match typed {
                "" => least,
                typed => match typed.parse::<u64>() {
                    Ok(count) if (least..=most).contains(&count) => count,
                    _ => {
                        return Err(format!(
                            "a `{}` has from {least} to {most} {what}, not `{typed}`",
                            block.name
                        ));
                    }
                },
            };
            value = (count != least).then_some(Expr::Int(count));
        }
        // The pins it has now, and those it would have.
        let mut given = instance.params.clone();
        match &value {
            Some(value) => given.insert(name.to_owned(), value.clone()),
            None => given.remove(name),
        };
        let names = |given: &BTreeMap<String, Expr>| -> Vec<&'static str> {
            let pins = block.pins_for(&block.numbers(given));
            pins.into_iter().map(|pin| pin.name).collect()
        };
        let (before, after) = (names(&instance.params), names(&given));
        let going = before.iter().filter(|pin| !after.contains(pin));
        let Some(pin) = going
            .into_iter()
            .find(|pin| instance.conn.contains_key(**pin))
        else {
            return Ok(value);
        };
        let without = match counted {
            Some(_) => {
                let what = if name == "OUTPUTS" {
                    "outputs"
                } else {
                    "inputs"
                };
                let count = block.count(&block.numbers(&given));
                format!("a `{}` of {count} {what} has no `{pin}`", block.name)
            }
            None => format!("the `{}` would then have no `{pin}`", block.name),
        };
        Err(format!(
            "`{}.{pin}` is connected, and {without}: clear `{pin}` in its properties first",
            instance.name
        ))
    }

    /// Sets a field of [`Editor::properties`], as one step. If it is
    /// refused, says why in the message and returns false.
    pub fn set(&mut self, id: &str, key: &str, value: &str) -> bool {
        self.message = None;
        // A state merged into one that is the same as it.
        if key == "merge" {
            let module = self.document.module();
            let into = module
                .fsm
                .as_ref()
                .and_then(|fsm| fsm.states.iter().find(|state| state.name == value.trim()));
            let made = match into {
                Some(into) => crate::fsm_edit::merge(module, id, &into.id.clone()),
                None => Err(format!("there is no state `{}`", value.trim())),
            };
            return match made {
                Ok(next) => self.become_module(next),
                Err(why) => {
                    self.message = Some(why);
                    false
                }
            };
        }
        // The machine's state in the waveform: the probe of its state.
        if id.is_empty() && key == "fsm:probe" {
            return self.set(crate::fsm::STATE, "probe", value);
        }
        // A field of a state machine, a state or a transition.
        if let Some(made) = crate::fsm_edit::set(self.document.module(), id, key, value) {
            return match made {
                Ok(next) => self.become_module(next),
                Err(why) => {
                    self.message = Some(why);
                    false
                }
            };
        }
        let value = value.trim();
        let expr = |text: &str| Expr::parse(text).map_err(|error| error.to_string());
        let identifier = |name: &str| {
            let mut chars = name.chars();
            chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let module = self.document.module();
        let command = match (key, key.split_once(':')) {
            // A name is written into the Verilog: it must be one there.
            // An empty one, or one with a dot, is said of by the module's
            // own rules.
            ("name", _) if !value.is_empty() && !value.contains('.') && !identifier(value) => {
                Err(format!(
                    "`{value}` cannot be a name: letters, digits and `_`, not starting with a digit"
                ))
            }
            ("name", _) => Ok(Command::Rename {
                id: id.to_owned(),
                name: value.to_owned(),
            }),
            ("width", _) => expr(value).map(|width| Command::SetWidth {
                id: id.to_owned(),
                width,
            }),
            ("dir", _) => match value {
                "in" => Ok(Dir::In),
                "out" => Ok(Dir::Out),
                "inout" => Ok(Dir::InOut),
                other => Err(format!("`{other}` is not a direction")),
            }
            .map(|dir| Command::SetDir {
                port: id.to_owned(),
                dir,
            }),
            ("place", _) => match value.parse::<usize>() {
                Ok(place) if (1..=module.ports.len()).contains(&place) => Ok(Command::MovePort {
                    id: id.to_owned(),
                    index: place - 1,
                }),
                _ => Err(format!(
                    "`{value}` is not a place among the ports: 1 to {}",
                    module.ports.len()
                )),
            },
            ("side", _) => match value {
                "auto" => Ok(Side::Auto),
                "left" => Ok(Side::Left),
                "right" => Ok(Side::Right),
                other => Err(format!("`{other}` is not a side: auto, left or right")),
            }
            .map(|side| Command::SetSide {
                port: id.to_owned(),
                side,
            }),
            ("show", _) => {
                let port = module.ports.iter().find(|port| port.id == id);
                let show = Show::ALL.into_iter().find(|show| show.name() == value);
                match (port, show) {
                    (None, _) => Err(format!("there is no port `{id}`")),
                    (_, None) => Err(format!(
                        "`{value}` is not a way to show a port: plain, switch, button, clock, lamp or digit"
                    )),
                    (Some(port), Some(show)) => {
                        let fits = Show::for_port(port.dir, plain_width(module, port));
                        match fits.contains(&show) {
                            true => Ok(Command::SetShow {
                                port: id.to_owned(),
                                show,
                            }),
                            false => Err(format!(
                                "`{}` cannot be shown as a {value}: {}",
                                port.name,
                                show_is_for(show)
                            )),
                        }
                    }
                }
            }
            ("start", _) => {
                let port = module.ports.iter().find(|port| port.id == id);
                match port {
                    None => Err(format!("there is no port `{id}`")),
                    Some(port) if port.dir != Dir::In => Err(format!(
                        "`{}` is not an input: only an input has a value at the start",
                        port.name
                    )),
                    Some(port) => start_value(value, plain_width(module, port)).map(|start| {
                        Command::SetStart {
                            port: id.to_owned(),
                            start,
                        }
                    }),
                }
            }
            ("tap", _) => return self.tap(id, value),
            ("join", _) => return self.join(value),
            ("names", _) => read_names(value).map(|names| Command::SetNames { names }),
            ("probe", _) if module.names.iter().any(|set| set.name == value) => {
                let own = module.probes.iter().filter(|probe| probe.is_own());
                let probe = { own }.find(|probe| probe.of == id);
                let names = Some(value.to_owned());
                match probe {
                    Some(probe) => Ok(Command::SetProbeNames {
                        probe: probe.id.clone(),
                        names,
                    }),
                    None => {
                        let (index, of) = (module.probes.len(), id.to_owned());
                        let id = self.new_id('b', &[]);
                        let probe = Probe {
                            id,
                            of,
                            radix: Radix::Hex,
                            via: Vec::new(),
                            names,
                        };
                        return self.apply(&[Command::AddProbe { index, probe }]);
                    }
                }
            }
            ("probe", _) => {
                let own = module.probes.iter().filter(|probe| probe.is_own());
                let probe = { own }.find(|probe| probe.of == id);
                let radix = RADIXES.iter().find(|(name, _)| *name == value);
                // A radix chosen for a probe written with names: the
                // names go.
                if let (Some(probe), Some((_, Some(radix)))) = (probe, radix)
                    && probe.names.is_some()
                {
                    return self.apply(&[
                        Command::SetProbeNames {
                            probe: probe.id.clone(),
                            names: None,
                        },
                        Command::SetRadix {
                            probe: probe.id.clone(),
                            radix: *radix,
                        },
                    ]);
                }
                match (probe, radix) {
                    (_, None) => Err(format!("`{value}` is not a way to write a probe's value")),
                    (None, Some((_, None))) => return true,
                    (Some(probe), Some((_, None))) => Ok(Command::RemoveProbe {
                        id: probe.id.clone(),
                    }),
                    (Some(probe), Some((_, Some(radix)))) => Ok(Command::SetRadix {
                        probe: probe.id.clone(),
                        radix: *radix,
                    }),
                    (None, Some((_, Some(radix)))) => {
                        let (index, of, radix) = (module.probes.len(), id.to_owned(), *radix);
                        let id = self.new_id('b', &[]);
                        return self.apply(&[Command::AddProbe {
                            index,
                            probe: Probe {
                                id,
                                of,
                                radix,
                                via: Vec::new(),
                                names: None,
                            },
                        }]);
                    }
                }
            }
            ("note", _) => Ok(Command::SetNote {
                id: (!id.is_empty()).then(|| id.to_owned()),
                note: value.to_owned(),
            }),
            (_, Some(("pin", pin))) => {
                let instance = module.instances.iter().find(|each| each.id == id);
                let connected = instance.is_some_and(|instance| instance.conn.contains_key(pin));
                // Taken off what it is on, and the wires that end on it
                // with it: a wire left reaching a pin that is on
                // nothing would show a connection there is not.
                let was_on = instance.and_then(|instance| instance.conn.get(pin));
                let label = instance.map(|instance| format!("{}.{pin}", instance.name));
                let at = self
                    .scene
                    .pins()
                    .iter()
                    .find(|each| Some(&each.label) == label.as_ref());
                let at = at.map(|pin| pin.at);
                let ends_here = |wire: &&Wire| {
                    Some(&wire.net) == was_on
                        && (wire.path.first().copied() == at || wire.path.last().copied() == at)
                };
                let mut off: Vec<Command> = match connected && at.is_some() {
                    true => module
                        .geometry
                        .wires
                        .iter()
                        .filter(ends_here)
                        .map(|wire| Command::RemoveWire {
                            id: wire.id.clone(),
                        })
                        .collect(),
                    false => Vec::new(),
                };
                if connected {
                    off.push(Command::Disconnect {
                        instance: id.to_owned(),
                        pin: pin.to_owned(),
                    });
                }
                // By the name of a port or a net, or nothing to take
                // it off whatever it is on.
                let port = module.ports.iter().find(|port| port.name == value);
                let net = module.nets.iter().find(|net| net.name == value);
                let signal = port.map(|port| &port.id).or(net.map(|net| &net.id));
                let group: Vec<Command> = match (value, signal) {
                    ("", _) => off,
                    (_, Some(signal)) => {
                        let on = Command::Connect {
                            instance: id.to_owned(),
                            pin: pin.to_owned(),
                            signal: signal.clone(),
                        };
                        off.into_iter().chain([on]).collect()
                    }
                    (_, None) => {
                        self.message = Some(format!("there is no port or net called `{value}`"));
                        return false;
                    }
                };
                return group.is_empty() || self.apply(&group);
            }
            (_, Some(("param", name))) => {
                self.param_as(id, name, value)
                    .map(|value| Command::SetParam {
                        instance: id.to_owned(),
                        name: name.to_owned(),
                        value,
                    })
            }
            (_, Some(("default", name))) => {
                let mut params = module.params.clone();
                match value {
                    "" => {
                        params.retain(|param| param.name != name);
                        Ok(())
                    }
                    value => expr(value).map(|default| {
                        for param in params.iter_mut().filter(|param| param.name == name) {
                            param.default = default.clone();
                        }
                    }),
                }
                .map(|()| Command::SetModuleParams { params })
            }
            ("new-param", _) if !identifier(value) => Err(format!(
                "`{value}` cannot name a parameter: letters, digits and `_`, not starting with a digit"
            )),
            ("new-param", _) => {
                let mut params = module.params.clone();
                params.push(ParamDef {
                    name: value.to_owned(),
                    default: Expr::Int(1),
                });
                Ok(Command::SetModuleParams { params })
            }
            _ => Err(format!("there is nothing called `{key}` to set")),
        };
        match command {
            Ok(command) => self.apply(&[command]),
            Err(reason) => {
                self.message = Some(reason);
                false
            }
        }
    }

    /// What is unfinished or wrong in the module, as far as the module
    /// alone shows: where the drawing disagrees with the netlist, wire
    /// ends on nothing, and connections not yet drawn.
    pub fn problems(&self) -> Vec<Problem> {
        let module = self.document.module();
        let mut problems: Vec<Problem> = disagreements(module, &self.parts)
            .into_iter()
            .map(|text| Problem { text, at: None })
            .collect();
        problems.extend(self.machine_problems());
        for instance in &module.instances {
            // A connection to a pin it does not have, as a file changed
            // by hand may hold: a gate given fewer inputs than are
            // connected.
            if let Some(part) = self.parts.part_of(instance) {
                let has = |pin: &String| part.pins.iter().any(|(name, ..)| name == pin);
                for pin in instance.conn.keys().filter(|pin| !has(pin)) {
                    problems.push(Problem {
                        text: format!(
                            "instance `{}` is connected at `{pin}`, a pin a `{}` does not have as it is",
                            instance.name, instance.of
                        ),
                        at: None,
                    });
                }
            }
            if self.parts.part(&instance.of).is_none() {
                problems.push(Problem {
                    text: format!(
                        "instance `{}` is of `{}`, which is not a block or a module of the project",
                        instance.name, instance.of
                    ),
                    at: None,
                });
            }
        }
        // A port shown in a way that does not fit it as it is now: its
        // width or its direction changed since.
        for port in &module.ports {
            let fits = Show::for_port(port.dir, plain_width(module, port));
            if !fits.contains(&port.show) {
                problems.push(Problem {
                    text: format!(
                        "port `{}` is shown as a {}, which is {}",
                        port.name,
                        port.show.name(),
                        show_is_for(port.show)
                    ),
                    at: None,
                });
            }
        }
        for end in dangling_ends(module, &self.parts) {
            let net = module
                .geometry
                .wires
                .iter()
                .find(|wire| wire.id == end.wire);
            let net = net.map_or(String::new(), |wire| self.signal_name(&wire.net));
            problems.push(Problem {
                text: format!(
                    "a wire of `{net}` ends on nothing at ({}, {})",
                    end.at.0, end.at.1
                ),
                at: Some(end.at),
            });
        }
        for net in unrouted(module, &self.parts) {
            let pieces: Vec<String> = net.islands.iter().map(|pins| pins.join(", ")).collect();
            problems.push(Problem {
                text: format!(
                    "`{}` is not drawn between {}",
                    self.signal_name(&net.signal),
                    pieces.join(" and ")
                ),
                at: net.anchors.first().copied(),
            });
        }
        problems
    }

    /// Moves the view so that a point of the sheet is in the middle.
    pub fn show(&mut self, at: (i32, i32)) {
        let (x, y) = self.view.to_screen((f64::from(at.0), f64::from(at.1)));
        let (width, height) = self.view.size;
        self.view.pan(width / 2.0 - x, height / 2.0 - y);
    }
}

/// A port's width as a plain number, with the module's parameters at
/// their defaults: what the ways to show it go by.
fn plain_width(module: &Module, port: &Port) -> Option<u64> {
    port.width.eval(&module.default_params()).ok()
}

/// A module's sets of names for values as they are written in its
/// properties: `mode[2]: 0 typed, 1 counted; other[3]: 7 all`.
pub fn names_text(sets: &[crate::model::NameSet]) -> String {
    let each = sets.iter().map(|set| {
        let values: Vec<String> = set
            .values
            .iter()
            .map(|(value, name)| format!("{value} {name}"))
            .collect();
        format!("{}[{}]: {}", set.name, set.width, values.join(", "))
    });
    each.collect::<Vec<_>>().join("; ")
}

/// The sets of names for values written as `names_text` writes them;
/// or what is wrong with it. Empty is none.
pub fn read_names(text: &str) -> Result<Vec<crate::model::NameSet>, String> {
    let mut sets: Vec<crate::model::NameSet> = Vec::new();
    for part in text
        .split([';', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let (head, list) = part.split_once(':').ok_or(format!(
            "`{part}`: a set is its name and width, as mode[2], a colon, and its values"
        ))?;
        let (name, width) = head
            .trim()
            .strip_suffix(']')
            .and_then(|head| head.split_once('['))
            .ok_or(format!(
                "`{}`: a set is named with its width, as mode[2]",
                head.trim()
            ))?;
        let name = name.trim();
        let mut chars = name.chars();
        let identifier = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !identifier || RADIXES.iter().any(|(radix, _)| *radix == name) {
            return Err(format!(
                "`{name}` cannot name a set: a name of letters, digits and _, not a radix's"
            ));
        }
        if sets.iter().any(|set| set.name == name) {
            return Err(format!("there are two sets named `{name}`"));
        }
        let width: u64 = match width.trim().parse() {
            Ok(width @ 1..=64) => width,
            _ => return Err(format!("`{}`: a set's width is 1 to 64 bits", width.trim())),
        };
        let mut values = BTreeMap::new();
        for entry in list
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            let (number, value_name) = entry
                .split_once(char::is_whitespace)
                .map(|(number, rest)| (number, rest.trim()))
                .ok_or(format!(
                    "`{entry}`: each value is a number and its name, as 0 typed"
                ))?;
            let value = start_value(number, Some(width))
                .map_err(|why| format!("in `{name}`: {why}"))?
                .unwrap_or(0);
            if values.insert(value, value_name.to_owned()).is_some() {
                return Err(format!("in `{name}`: {value} is named twice"));
            }
        }
        if values.is_empty() {
            return Err(format!("`{name}` names no values"));
        }
        sets.push(crate::model::NameSet {
            name: name.to_owned(),
            width,
            values,
        });
    }
    Ok(sets)
}

/// An input's value at the start, as typed: nothing for 0, else a
/// number, `0x` hex or `0b` binary, that fits in its width.
fn start_value(text: &str, width: Option<u64>) -> Result<Option<u64>, String> {
    let text = text.trim().replace('_', "");
    if text.is_empty() {
        return Ok(None);
    }
    let lower = text.to_ascii_lowercase();
    let read = match (lower.strip_prefix("0x"), lower.strip_prefix("0b")) {
        (Some(hex), _) => u64::from_str_radix(hex, 16),
        (_, Some(binary)) => u64::from_str_radix(binary, 2),
        _ => lower.parse(),
    };
    let value =
        read.map_err(|_| format!("`{text}` is not a number: write one, 0x hex or 0b binary"))?;
    match width {
        Some(bits) if bits < 64 && value >> bits != 0 => {
            Err(format!("`{text}` does not fit in {bits} bits"))
        }
        _ => Ok((value != 0).then_some(value)),
    }
}

/// What a way of showing a port is for.
fn show_is_for(show: Show) -> &'static str {
    match show {
        Show::Switch | Show::Button | Show::Clock => "for an input of one bit",
        Show::Lamp => "for an output of one bit",
        Show::Digit => "for an output",
        Show::Plain => "for any port",
    }
}

/// Adds what takes the ends of `module`'s wires (but those `skip` says)
/// on the pins `moves` moves, from where each was to where it is: a wire
/// whose ends both move alike goes whole; else its moved ends go, the
/// wire bending to meet them, its corners on the pins `new` has kept.
fn follow_wires(
    module: &Module,
    moves: &[(Point, Point, &str)],
    new: &[crate::symbol::PinPoint],
    skip: &dyn Fn(&Wire) -> bool,
    group: &mut Vec<Command>,
) {
    for wire in module
        .geometry
        .wires
        .iter()
        .filter(|wire| !skip(wire) && wire.path.len() > 1)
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
}
