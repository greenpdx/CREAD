//! Edits to a state machine, each from a module to the module it
//! becomes. The editor applies the result as one step, which undo takes
//! back whole; whether it is sound is for the document to judge.

use std::collections::{BTreeMap, BTreeSet};

use crate::editor::Field;
use crate::expr::Expr;
use crate::fsm::{Encoding, Fsm, Reset, ResetKind, State, Transition};
use crate::model::{Dir, Id, Module, Place, Port};

/// Whether a module can hold a state machine: it is one already, or it
/// is not yet a drawing of blocks.
pub fn can_hold(module: &Module) -> bool {
    module.fsm.is_some()
        || (module.instances.is_empty()
            && module.nets.is_empty()
            && module.geometry.wires.is_empty())
}

/// A state put down at `at`, with the name `name`. A module that is not
/// yet a machine becomes one, starting in it; it is given a clock and a
/// reset, `clk` and `rst`, unless it has inputs of those names.
pub fn add_state(
    module: &Module,
    id: Id,
    name: String,
    at: (i32, i32),
    fresh: &mut dyn FnMut(char) -> Id,
) -> Result<Module, String> {
    if !can_hold(module) {
        return Err(
            "a state goes in a state machine, or in a module with nothing in it yet".into(),
        );
    }
    let mut module = module.clone();
    if module.fsm.is_none() {
        let mut input = |module: &mut Module, name: &str, y: i32| {
            if let Some(port) = module.ports.iter().find(|port| port.name == name) {
                return port.id.clone();
            }
            let port = Port {
                id: fresh('p'),
                name: name.to_owned(),
                dir: Dir::In,
                width: Expr::Int(1),
                side: Default::default(),
                show: Default::default(),
                note: String::new(),
                start: None,
            };
            module.geometry.places.push(Place {
                of: port.id.clone(),
                x: at.0 - 10,
                y: at.1 + y,
                rot: 0,
            });
            let id = port.id.clone();
            module.ports.push(port);
            id
        };
        let clock = input(&mut module, "clk", -1);
        let reset = input(&mut module, "rst", 1);
        module.fsm = Some(Fsm {
            clock,
            reset: Some(Reset {
                port: reset,
                kind: ResetKind::Sync,
                low: false,
            }),
            start: id.clone(),
            encoding: Encoding::Binary,
            safe: false,
            defaults: BTreeMap::new(),
            states: Vec::new(),
            transitions: Vec::new(),
        });
    }
    let fsm = module.fsm.as_mut().expect("made above");
    fsm.states.push(State {
        id,
        name,
        x: at.0,
        y: at.1,
        outputs: BTreeMap::new(),
        note: String::new(),
    });
    Ok(module)
}

/// A transition from one state to another, or to itself, taken always
/// until it is given a condition; tried after those out of its state
/// already.
pub fn add_transition(module: &Module, id: Id, from: &str, to: &str) -> Result<Module, String> {
    let mut module = module.clone();
    let fsm = module
        .fsm
        .as_mut()
        .ok_or("this module is not a state machine")?;
    for end in [from, to] {
        if fsm.state(end).is_none() {
            return Err(format!("there is no state `{end}`"));
        }
    }
    fsm.transitions.push(Transition {
        id,
        from: from.to_owned(),
        to: to.to_owned(),
        when: String::new(),
        outputs: BTreeMap::new(),
    });
    Ok(module)
}

/// The states among `ids` moved by `by`, and the ports among them.
pub fn move_by(module: &Module, ids: &BTreeSet<Id>, by: (i32, i32)) -> Module {
    let mut module = module.clone();
    if let Some(fsm) = module.fsm.as_mut() {
        for state in fsm
            .states
            .iter_mut()
            .filter(|state| ids.contains(&state.id))
        {
            state.x += by.0;
            state.y += by.1;
        }
    }
    for place in module
        .geometry
        .places
        .iter_mut()
        .filter(|place| ids.contains(&place.of))
    {
        place.x += by.0;
        place.y += by.1;
    }
    module
}

/// The states and transitions among `ids` taken away, and the
/// transitions to and from those states with them. The machine starts
/// in the first state left if its start is taken. Without states, it is
/// a module of ports and nothing else again.
pub fn remove(module: &Module, ids: &BTreeSet<Id>) -> Module {
    let mut module = module.clone();
    let Some(fsm) = module.fsm.as_mut() else {
        return module;
    };
    fsm.states.retain(|state| !ids.contains(&state.id));
    let left: BTreeSet<&Id> = fsm.states.iter().map(|state| &state.id).collect();
    fsm.transitions.retain(|each| {
        !ids.contains(&each.id) && left.contains(&each.from) && left.contains(&each.to)
    });
    match fsm.states.first() {
        None => module.fsm = None,
        Some(first) if !left.contains(&fsm.start) => fsm.start = first.id.clone(),
        Some(_) => {}
    }
    module
}

/// What a copy takes: the states among `ids`, and the transitions
/// between them that are among `ids` or whose ends both are.
pub fn copied(module: &Module, ids: &BTreeSet<Id>) -> (Vec<State>, Vec<Transition>) {
    let Some(fsm) = &module.fsm else {
        return (Vec::new(), Vec::new());
    };
    let states: Vec<State> = fsm
        .states
        .iter()
        .filter(|state| ids.contains(&state.id))
        .cloned()
        .collect();
    let has = |id: &Id| states.iter().any(|state| state.id == *id);
    let transitions = fsm
        .transitions
        .iter()
        .filter(|each| has(&each.from) && has(&each.to))
        .cloned()
        .collect();
    (states, transitions)
}

/// States and transitions put in, with new IDs and names, moved by
/// `by`. Returns the module and the new IDs.
pub fn pasted(
    module: &Module,
    states: &[State],
    transitions: &[Transition],
    by: (i32, i32),
    fresh: &mut dyn FnMut(char) -> Id,
) -> Result<(Module, Vec<Id>), String> {
    if module.fsm.is_none() {
        return Err("states are pasted into a state machine".into());
    }
    let mut module = module.clone();
    let fsm = module.fsm.as_mut().expect("checked");
    let mut ids = BTreeMap::new();
    let mut names: BTreeSet<String> = fsm.states.iter().map(|state| state.name.clone()).collect();
    let mut made = Vec::new();
    for state in states {
        let id = fresh('s');
        let name = (1..)
            .map(|number| format!("{}_{number}", state.name))
            .find(|name| !names.contains(name))
            .expect("a number is free");
        names.insert(name.clone());
        ids.insert(state.id.clone(), id.clone());
        made.push(id.clone());
        fsm.states.push(State {
            id,
            name,
            x: state.x + by.0,
            y: state.y + by.1,
            ..state.clone()
        });
    }
    for transition in transitions {
        let id = fresh('t');
        made.push(id.clone());
        fsm.transitions.push(Transition {
            id,
            from: ids[&transition.from].clone(),
            to: ids[&transition.to].clone(),
            ..transition.clone()
        });
    }
    Ok((module, made))
}

fn field(key: &str, label: &str, value: &str) -> Field {
    Field {
        key: key.to_owned(),
        label: label.to_owned(),
        value: value.to_owned(),
        ..Field::default()
    }
}

fn choice(key: &str, label: &str, value: &str, choices: &[&str]) -> Field {
    Field {
        choices: choices.iter().map(|each| (*each).to_owned()).collect(),
        ..field(key, label, value)
    }
}

/// The outputs of the module, each with what `set` gives it, for fields
/// keyed `out:<name>`; what is not set shows `unset` as its hint.
fn output_fields(module: &Module, set: &BTreeMap<Id, String>, unset: &str) -> Vec<Field> {
    module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::Out)
        .map(|port| Field {
            hint: unset.to_owned(),
            ..field(
                &format!("out:{}", port.name),
                &port.name,
                set.get(&port.id).map_or("", String::as_str),
            )
        })
        .collect()
}

fn port_name(module: &Module, id: &str) -> String {
    module
        .ports
        .iter()
        .find(|port| port.id == id)
        .map_or(id.to_owned(), |port| port.name.clone())
}

/// The fields of the machine, shown with the module's own when nothing
/// is selected: its clock and reset, where it starts, how its states are
/// encoded, and what its outputs are by default.
pub fn machine_fields(module: &Module) -> Vec<Field> {
    let Some(fsm) = &module.fsm else {
        return Vec::new();
    };
    let one_bit: Vec<&str> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::In && port.width == Expr::Int(1))
        .map(|port| port.name.as_str())
        .collect();
    let mut resets = vec!["none"];
    resets.extend(one_bit.iter().copied());
    let states: Vec<&str> = fsm.states.iter().map(|state| state.name.as_str()).collect();
    let state_name = |id: &str| {
        fsm.state(id)
            .map_or(id.to_owned(), |state| state.name.clone())
    };
    let mut fields = vec![
        choice(
            "fsm:clock",
            "clock",
            &port_name(module, &fsm.clock),
            &one_bit,
        ),
        choice(
            "fsm:reset",
            "reset",
            &fsm.reset
                .as_ref()
                .map_or("none".to_owned(), |reset| port_name(module, &reset.port)),
            &resets,
        ),
    ];
    if let Some(reset) = &fsm.reset {
        fields.push(choice(
            "fsm:reset_kind",
            "reset is",
            match reset.kind {
                ResetKind::Sync => "on the clock",
                ResetKind::Async => "at once",
            },
            &["on the clock", "at once"],
        ));
        fields.push(choice(
            "fsm:reset_low",
            "reset while",
            if reset.low { "0" } else { "1" },
            &["1", "0"],
        ));
    }
    fields.push(choice(
        "fsm:start",
        "starts in",
        &state_name(&fsm.start),
        &states,
    ));
    fields.push(choice(
        "fsm:encoding",
        "states encoded",
        match fsm.encoding {
            Encoding::Binary => "binary",
            Encoding::Gray => "gray",
            Encoding::OneHot => "one-hot",
        },
        &["binary", "gray", "one-hot"],
    ));
    fields.push(choice(
        "fsm:safe",
        "from a code no state has",
        if fsm.safe { "go to the start" } else { "stay" },
        &["stay", "go to the start"],
    ));
    // Its state in the waveform, by name or as a number.
    let probe = module
        .probes
        .iter()
        .find(|probe| probe.is_own() && probe.of == crate::fsm::STATE);
    fields.push(choice(
        "fsm:probe",
        "its state in the waveform",
        probe.map_or("none", |probe| crate::editor::radix_name(probe.radix)),
        &["none", "state", "binary", "hex", "decimal"],
    ));
    for mut each in output_fields(module, &fsm.defaults, "0") {
        each.key = each.key.replacen("out:", "fsm:default:", 1);
        each.label = format!("{} by default", each.label);
        fields.push(each);
    }
    fields
}

/// The fields of a state: its name, the outputs it sets, its note.
pub fn state_fields(module: &Module, state: &State) -> Vec<Field> {
    let mut fields = vec![field("name", "name", &state.name)];
    fields.extend(output_fields(module, &state.outputs, "as by default"));
    fields.push(field("note", "note", &state.note));
    fields
}

/// The fields of a transition: where it goes, when, which it is among
/// those out of its state, and the outputs it sets.
pub fn transition_fields(module: &Module, transition: &Transition) -> Vec<Field> {
    let fsm = module.fsm.as_ref().expect("a transition is of a machine");
    let name = |id: &str| {
        fsm.state(id)
            .map_or(id.to_owned(), |state| state.name.clone())
    };
    let out: Vec<&Transition> = fsm.out_of(&transition.from).collect();
    let place = out
        .iter()
        .position(|each| each.id == transition.id)
        .unwrap_or(0)
        + 1;
    let places: Vec<String> = (1..=out.len()).map(|number| number.to_string()).collect();
    let mut fields = vec![
        Field {
            fixed: true,
            ..field("", "from", &name(&transition.from))
        },
        Field {
            fixed: true,
            ..field("", "to", &name(&transition.to))
        },
        Field {
            hint: "always".into(),
            ..field("when", "when", &transition.when)
        },
        Field {
            choices: places,
            hint: format!("1 is tried first, of {}", out.len()),
            ..field("order", "tried", &place.to_string())
        },
    ];
    fields.extend(output_fields(
        module,
        &transition.outputs,
        "as in its state",
    ));
    fields
}

/// An output port by name, or why not.
fn output_id(module: &Module, name: &str) -> Result<Id, String> {
    module
        .ports
        .iter()
        .find(|port| port.name == name && port.dir == Dir::Out)
        .map(|port| port.id.clone())
        .ok_or_else(|| format!("`{name}` is not an output"))
}

/// An output set to `value`, or left unset when it is empty.
fn set_output(outputs: &mut BTreeMap<Id, String>, id: Id, value: &str) {
    match value.trim() {
        "" => {
            outputs.remove(&id);
        }
        value => {
            outputs.insert(id, value.to_owned());
        }
    }
}

/// A field of the machine, a state or a transition set: `id` is empty
/// for the machine. Returns the module it makes, or why not; `None` if
/// the field is not one of these.
pub fn set(module: &Module, id: &str, key: &str, value: &str) -> Option<Result<Module, String>> {
    let fsm = module.fsm.as_ref()?;
    let mut next = module.clone();
    let machine = next.fsm.as_mut().expect("a machine");
    let input = |name: &str| {
        module
            .ports
            .iter()
            .find(|port| port.name == name && port.dir == Dir::In)
            .map(|port| port.id.clone())
            .ok_or_else(|| format!("`{name}` is not an input"))
    };
    let state_by_name = |name: &str| {
        fsm.states
            .iter()
            .find(|state| state.name == name)
            .map(|state| state.id.clone())
            .ok_or_else(|| format!("there is no state `{name}`"))
    };
    let result: Result<(), String> = if id.is_empty() {
        match key.strip_prefix("fsm:")? {
            "clock" => input(value).map(|port| machine.clock = port),
            "reset" if value == "none" => {
                machine.reset = None;
                Ok(())
            }
            "reset" => input(value).map(|port| {
                let (kind, low) = fsm
                    .reset
                    .as_ref()
                    .map_or((ResetKind::Sync, false), |reset| (reset.kind, reset.low));
                machine.reset = Some(Reset { port, kind, low });
            }),
            "reset_kind" => match (machine.reset.as_mut(), value) {
                (Some(reset), "on the clock") => {
                    reset.kind = ResetKind::Sync;
                    Ok(())
                }
                (Some(reset), "at once") => {
                    reset.kind = ResetKind::Async;
                    Ok(())
                }
                (None, _) => Err("the machine has no reset".into()),
                (_, other) => Err(format!("`{other}` is not \"on the clock\" or \"at once\"")),
            },
            "reset_low" => match (machine.reset.as_mut(), value) {
                (Some(reset), "1" | "0") => {
                    reset.low = value == "0";
                    Ok(())
                }
                (None, _) => Err("the machine has no reset".into()),
                (_, other) => Err(format!(
                    "a reset is active while 1 or while 0, not `{other}`"
                )),
            },
            "start" => state_by_name(value).map(|state| machine.start = state),
            "encoding" => match value {
                "binary" => Ok(Encoding::Binary),
                "gray" => Ok(Encoding::Gray),
                "one-hot" => Ok(Encoding::OneHot),
                other => Err(format!("`{other}` is not binary, gray or one-hot")),
            }
            .map(|encoding| machine.encoding = encoding),
            "safe" => match value {
                "stay" => Ok(false),
                "go to the start" => Ok(true),
                other => Err(format!("`{other}` is not \"stay\" or \"go to the start\"")),
            }
            .map(|safe| machine.safe = safe),
            other => {
                let output = other.strip_prefix("default:")?;
                output_id(module, output).map(|port| set_output(&mut machine.defaults, port, value))
            }
        }
    } else if let Some(state) = machine.states.iter_mut().find(|state| state.id == id) {
        match key {
            "name" => {
                state.name = value.trim().to_owned();
                Ok(())
            }
            "note" => {
                state.note = value.to_owned();
                Ok(())
            }
            other => {
                let output = other.strip_prefix("out:")?;
                output_id(module, output).map(|port| set_output(&mut state.outputs, port, value))
            }
        }
    } else {
        let index = machine.transitions.iter().position(|each| each.id == id)?;
        match key {
            "when" => {
                machine.transitions[index].when = value.trim().to_owned();
                Ok(())
            }
            // Among those out of its state: moved to be the one tried in
            // that place.
            "order" => {
                let from = machine.transitions[index].from.clone();
                let places: Vec<usize> = (0..machine.transitions.len())
                    .filter(|each| machine.transitions[*each].from == from)
                    .collect();
                match value.parse::<usize>() {
                    Ok(place) if (1..=places.len()).contains(&place) => {
                        let moved = machine.transitions.remove(index);
                        // Where the one now in that place is, after the
                        // removal; or after the last of them.
                        let others: Vec<usize> = (0..machine.transitions.len())
                            .filter(|each| machine.transitions[*each].from == from)
                            .collect();
                        let at = match others.get(place - 1) {
                            Some(at) => *at,
                            None => others
                                .last()
                                .map_or(machine.transitions.len(), |last| last + 1),
                        };
                        machine.transitions.insert(at, moved);
                        Ok(())
                    }
                    _ => Err(format!("`{value}` is not a place: 1 to {}", places.len())),
                }
            }
            other => {
                let output = other.strip_prefix("out:")?;
                output_id(module, output)
                    .map(|port| set_output(&mut machine.transitions[index].outputs, port, value))
            }
        }
    };
    Some(result.map(|()| next))
}

/// A state merged into another that is the same: the transitions into it
/// go to the other, those out of it go, and so does it. The machine
/// starts in the other if it started in it.
pub fn merge(module: &Module, gone: &str, into: &str) -> Result<Module, String> {
    let mut module = module.clone();
    let fsm = module
        .fsm
        .as_mut()
        .ok_or("this module is not a state machine")?;
    if gone == into || fsm.state(gone).is_none() || fsm.state(into).is_none() {
        return Err("a state is merged into another state".into());
    }
    fsm.transitions.retain(|each| each.from != gone);
    for each in fsm.transitions.iter_mut().filter(|each| each.to == gone) {
        each.to = into.to_owned();
    }
    fsm.states.retain(|state| state.id != gone);
    if fsm.start == gone {
        fsm.start = into.to_owned();
    }
    Ok(module)
}
