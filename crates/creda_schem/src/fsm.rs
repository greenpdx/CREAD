//! A module that is a state machine: states drawn as circles, and
//! transitions between them, each with the condition that takes it.
//!
//! The module's ports are its own, as for any module. One input is the
//! clock, and one may be the reset. In a state, the transitions out of it
//! are tried in the order they are listed, and the first whose condition
//! is 1 is taken; with none, the machine stays. Each output has a value
//! by default; a state may set outputs while the machine is in it, and a
//! transition may set them while it is the one being taken, which wins
//! over the state.
//!
//! States have IDs that start `s_`, transitions `t_`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer};

use crate::model::{Dir, Id, Module, is_id};

/// The ID by which the state of a machine is a signal: probed, shown in
/// the waveform and while simulating, as a port or net is. A machine
/// has no nets, so no net has it.
pub const STATE: &str = "n_state";

/// The name of the state of a machine as a signal: `state`, or `state_`
/// if a port has that name.
pub fn state_name(module: &Module) -> &'static str {
    match module.ports.iter().any(|port| port.name == "state") {
        true => "state_",
        false => "state",
    }
}

/// Each state's code and name, in the order of the states: for writing
/// the state of a machine by name.
pub fn state_names(fsm: &Fsm) -> Vec<(u64, String)> {
    let (_, codes) = crate::lower_fsm::codes(fsm);
    codes
        .into_iter()
        .zip(fsm.states.iter().map(|state| state.name.clone()))
        .collect()
}

/// A state machine: what a module is, instead of a drawing of blocks.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fsm {
    /// The input port whose rising edge moves the machine on.
    pub clock: Id,
    /// The input that puts it back in its first state, if it has one.
    #[serde(default, deserialize_with = "some")]
    pub reset: Option<Reset>,
    /// The state it is reset to, and starts in.
    pub start: Id,
    #[serde(default)]
    pub encoding: Encoding,
    /// True if, in a code no state has, it goes to its start state on
    /// the next clock; else it stays there.
    #[serde(default)]
    pub safe: bool,
    /// What each output is when neither the state nor the transition
    /// being taken says otherwise, by the output's ID; 0 for one not
    /// here.
    #[serde(default)]
    pub defaults: BTreeMap<Id, String>,
    /// In the order they were made: the order binary numbers them in.
    #[serde(default)]
    pub states: Vec<State>,
    /// Those out of one state are tried in the order they are here.
    #[serde(default)]
    pub transitions: Vec<Transition>,
}

/// The reset of a state machine.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reset {
    /// The input port that resets it.
    pub port: Id,
    /// On the clock, or at once.
    #[serde(default)]
    pub kind: ResetKind,
    /// True if it resets while the port is 0.
    #[serde(default)]
    pub low: bool,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum ResetKind {
    /// On the rising edge of the clock.
    #[default]
    Sync,
    /// As soon as the reset is active, whatever the clock does.
    Async,
}

/// How the states are numbered in the register that holds which one the
/// machine is in. The machine behaves the same either way.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Encoding {
    /// 0, 1, 2 and so on, in as few bits as count them.
    #[default]
    Binary,
    /// The same number of bits, each state's code one bit from the
    /// one before.
    Gray,
    /// A bit for each state, that one alone 1.
    OneHot,
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub id: Id,
    pub name: String,
    /// Where its middle is drawn, on the grid.
    pub x: i32,
    pub y: i32,
    /// The outputs it sets while the machine is in it, by the output's
    /// ID: a value written as a number or an expression of the inputs.
    #[serde(default)]
    pub outputs: BTreeMap<Id, String>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub id: Id,
    pub from: Id,
    pub to: Id,
    /// The condition that takes it, an expression of the inputs of one
    /// bit; empty for always.
    #[serde(default)]
    pub when: String,
    /// The outputs it sets while it is the one being taken.
    #[serde(default)]
    pub outputs: BTreeMap<Id, String>,
}

/// Reads an optional record, as `fsm: Fsm(...)` in a module's file, as
/// there being one, without `Some` around it.
pub(crate) fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl Fsm {
    /// Every ID it holds: its states' and its transitions'.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        let states = self.states.iter().map(|state| state.id.as_str());
        states.chain(self.transitions.iter().map(|each| each.id.as_str()))
    }

    pub fn state(&self, id: &str) -> Option<&State> {
        self.states.iter().find(|state| state.id == id)
    }

    /// The transitions out of a state, in the order they are tried.
    pub fn out_of<'a>(&'a self, state: &'a str) -> impl Iterator<Item = &'a Transition> {
        self.transitions
            .iter()
            .filter(move |each| each.from == state)
    }
}

/// What is wrong with a module's state machine by itself, as sentences:
/// malformed or repeated IDs and names, references to states or ports
/// that are not there or are not what they must be, and a module that is
/// a drawing as well. `seen` holds the module's other IDs.
pub(crate) fn problems(module: &Module, fsm: &Fsm, seen: &mut BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    let mut id = |id: &str, kind: char, what: &str, problems: &mut Vec<String>| {
        if !is_id(id, kind) {
            problems.push(format!(
                "{what} has the ID `{id}`, which should be `{kind}_` and lower case letters or digits"
            ));
        }
        if !seen.insert(id.to_owned()) {
            problems.push(format!("the ID `{id}` is used more than once"));
        }
    };
    let mut names = BTreeSet::new();
    for state in &fsm.states {
        id(
            &state.id,
            's',
            &format!("state `{}`", state.name),
            &mut problems,
        );
        if state.name.is_empty() {
            problems.push("a state has no name".to_owned());
        } else if !names.insert(state.name.as_str()) {
            problems.push(format!(
                "the state name `{}` is used more than once",
                state.name
            ));
        }
    }
    let name_of = |state: &str| fsm.state(state).map(|state| state.name.clone());
    for transition in &fsm.transitions {
        id(&transition.id, 't', "a transition", &mut problems);
        for (end, state) in [("from", &transition.from), ("to", &transition.to)] {
            if fsm.state(state).is_none() {
                problems.push(format!(
                    "transition `{}` goes {end} `{state}`, which is not a state",
                    transition.id
                ));
            }
        }
    }
    if fsm.state(&fsm.start).is_none() {
        problems.push(format!(
            "the machine starts in `{}`, which is not a state",
            fsm.start
        ));
    }

    // The clock and the reset: inputs of one bit, and not the same one.
    let port = |id: &str| module.ports.iter().find(|port| port.id == id);
    let one_input = |id: &str, what: &str, problems: &mut Vec<String>| match port(id) {
        None => problems.push(format!("the {what} is `{id}`, which is not a port")),
        Some(port) if port.dir != Dir::In => problems.push(format!(
            "the {what} is `{}`, which is not an input",
            port.name
        )),
        Some(port) if port.width != crate::expr::Expr::Int(1) => problems.push(format!(
            "the {what} is `{}`, which is not one bit wide",
            port.name
        )),
        Some(_) => {}
    };
    one_input(&fsm.clock, "clock", &mut problems);
    if let Some(reset) = &fsm.reset {
        one_input(&reset.port, "reset", &mut problems);
        if reset.port == fsm.clock {
            problems.push("the reset is the clock".to_owned());
        }
    }

    // What sets outputs sets outputs.
    let outputs = |what: String, set: &BTreeMap<Id, String>, problems: &mut Vec<String>| {
        for id in set.keys() {
            match port(id) {
                None => problems.push(format!("{what} sets `{id}`, which is not a port")),
                Some(port) if port.dir != Dir::Out => problems.push(format!(
                    "{what} sets `{}`, which is not an output",
                    port.name
                )),
                Some(_) => {}
            }
        }
    };
    outputs(
        "the machine by default".to_owned(),
        &fsm.defaults,
        &mut problems,
    );
    for state in &fsm.states {
        outputs(
            format!("state `{}`", state.name),
            &state.outputs,
            &mut problems,
        );
    }
    for transition in &fsm.transitions {
        let between = match (name_of(&transition.from), name_of(&transition.to)) {
            (Some(from), Some(to)) => format!("the transition from `{from}` to `{to}`"),
            _ => format!("transition `{}`", transition.id),
        };
        outputs(between, &transition.outputs, &mut problems);
    }

    // Conditions and values: each read, of inputs that are there and
    // not the clock, a condition one bit and a value no wider than its
    // output.
    let params = module.default_params();
    let width = |port: &crate::model::Port| {
        port.width
            .eval(&params)
            .ok()
            .and_then(|width| u32::try_from(width).ok())
    };
    let inputs: BTreeMap<String, u32> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::In)
        .filter_map(|port| Some((port.name.clone(), width(port)?)))
        .collect();
    let clock = port(&fsm.clock).map_or("", |port| port.name.as_str());
    let values = |what: &str, set: &BTreeMap<Id, String>, problems: &mut Vec<String>| {
        for (id, text) in set {
            let Some(output) = port(id).filter(|port| port.dir == Dir::Out) else {
                continue;
            };
            let Some(bits) = width(output) else {
                continue;
            };
            if let Err(error) = crate::cond::value(text, bits, &inputs, clock) {
                problems.push(format!(
                    "{what} sets `{}` to `{text}`: {error}",
                    output.name
                ));
            }
        }
    };
    values("the machine by default", &fsm.defaults, &mut problems);
    for state in &fsm.states {
        values(
            &format!("state `{}`", state.name),
            &state.outputs,
            &mut problems,
        );
    }
    for transition in &fsm.transitions {
        let between = match (name_of(&transition.from), name_of(&transition.to)) {
            (Some(from), Some(to)) => format!("the transition from `{from}` to `{to}`"),
            _ => format!("transition `{}`", transition.id),
        };
        let when = &transition.when;
        if let Some(Err(error)) =
            (!when.trim().is_empty()).then(|| crate::cond::condition(when, &inputs, clock))
        {
            problems.push(format!("{between}, when `{when}`: {error}"));
        }
        values(&between, &transition.outputs, &mut problems);
    }

    // A state machine is not a drawing of blocks as well.
    if !module.instances.is_empty() || !module.nets.is_empty() || !module.geometry.wires.is_empty()
    {
        problems.push(
            "a state machine has instances, nets or wires: a module is a drawing of blocks or a state machine, not both"
                .to_owned(),
        );
    }
    problems
}
