//! What a run of a state machine has been through: the states it was
//! in, and the transitions it took. Worked out from the history, from
//! where it was last worked out to, so that a long run costs only what
//! is new.
//!
//! A transition is taken at a rising edge of the clock: the first out of
//! the state the machine was in whose condition held just before it,
//! with the inputs as they were then, unless the reset was active. The
//! states are those the register held a code of.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use creda_core::Value;
use creda_schem::cond::{Cond, parse};
use creda_schem::fsm::{Fsm, ResetKind, STATE};
use creda_schem::model::{Dir, Id, Module};

use crate::session::Session;

/// The states and transitions a run of one machine has been through.
#[derive(Clone, Debug, Default)]
pub struct Cover {
    /// The instance the machine is, by the IDs from the top.
    path: Vec<Id>,
    /// How far the history has been looked through, and what each of
    /// the tracks this needs held there.
    scanned: Option<u64>,
    last: HashMap<usize, Value>,
    pub states: BTreeSet<Id>,
    pub transitions: BTreeSet<Id>,
}

impl Cover {
    pub fn new(path: Vec<Id>) -> Cover {
        Cover {
            path,
            ..Cover::default()
        }
    }

    pub fn path(&self) -> &[Id] {
        &self.path
    }

    /// Looks through what the history has gained since last time, for
    /// the machine `module` is. A history that has gone back, as when
    /// the run is reset, is looked through again from its start.
    pub fn update(&mut self, session: &Session, module: &Module) {
        let Some(fsm) = &module.fsm else {
            return;
        };
        let history = session.history();
        if self
            .scanned
            .is_some_and(|scanned| scanned > history.end() || scanned < history.start())
        {
            *self = Cover::new(std::mem::take(&mut self.path));
        }
        // The tracks of the state, the clock, the reset and the inputs.
        let mut tracks: HashMap<Id, usize> = HashMap::new();
        for (_, signal) in session.level(&self.path) {
            tracks.insert(signal.id.clone(), signal.track());
        }
        let Some(&state) = tracks.get(STATE) else {
            return;
        };
        let Some(&clock) = tracks.get(&fsm.clock) else {
            return;
        };
        let reset = fsm
            .reset
            .as_ref()
            .and_then(|reset| Some((tracks.get(&reset.port)?, reset.low, reset.kind)));
        let inputs: Vec<(String, u32, usize)> = module
            .ports
            .iter()
            .filter(|port| port.dir == Dir::In)
            .filter_map(|port| {
                let width = port.width.eval(&module.default_params()).ok()? as u32;
                Some((port.name.clone(), width, *tracks.get(&port.id)?))
            })
            .collect();
        let widths: BTreeMap<String, u32> = inputs
            .iter()
            .map(|(name, width, _)| (name.clone(), *width))
            .collect();
        let conditions: Vec<Option<Cond>> = fsm
            .transitions
            .iter()
            .map(|each| match each.when.trim() {
                "" => Some(Cond::Number(1, 1)),
                text => parse(text).ok(),
            })
            .collect();
        let codes = creda_schem::lower_fsm::codes(fsm).1;

        // The changes since last time, an instant at a time.
        let from = self.scanned.unwrap_or(history.start());
        let mut changes: Vec<(u64, usize, Value)> = Vec::new();
        history.each_change_since(from, &mut |time, track, value| {
            changes.push((time, track, value))
        });
        let mut index = 0;
        while index < changes.len() {
            let time = changes[index].0;
            let end = changes[index..]
                .iter()
                .position(|change| change.0 != time)
                .map_or(changes.len(), |n| index + n);
            let group = &changes[index..end];
            // At `from` the values are those already held, where the last
            // look ended: a clock cannot be seen to rise there.
            let rises = group.iter().any(|(_, track, value)| {
                *track == clock
                    && value.to_u64() == Some(1)
                    && self.last.get(&clock).and_then(Value::to_u64) == Some(0)
            });
            let resetting = reset.is_some_and(|(track, low, _kind): (&usize, bool, ResetKind)| {
                self.last.get(track).and_then(Value::to_u64) == Some(u64::from(!low))
            });
            if rises && !resetting {
                self.take(fsm, &codes, &conditions, &widths, &inputs, state);
            }
            for (_, track, value) in group {
                self.last.insert(*track, value.clone());
            }
            if let Some(code) = self.last.get(&state).and_then(Value::to_u64)
                && let Some(number) = codes.iter().position(|each| *each == code)
            {
                self.states.insert(fsm.states[number].id.clone());
            }
            index = end;
        }
        self.scanned = Some(history.end());
    }

    /// Marks the transition taken at an edge, from the values before it.
    fn take(
        &mut self,
        fsm: &Fsm,
        codes: &[u64],
        conditions: &[Option<Cond>],
        widths: &BTreeMap<String, u32>,
        inputs: &[(String, u32, usize)],
        state: usize,
    ) {
        let Some(code) = self.last.get(&state).and_then(Value::to_u64) else {
            return;
        };
        let Some(number) = codes.iter().position(|each| *each == code) else {
            return;
        };
        let mut values = BTreeMap::new();
        for (name, _, track) in inputs {
            if let Some(value) = self.last.get(track).and_then(Value::to_u64) {
                values.insert(name.clone(), value);
            }
        }
        let from = &fsm.states[number].id;
        for (transition, condition) in fsm.transitions.iter().zip(conditions) {
            if transition.from != *from {
                continue;
            }
            let Some(condition) = condition else {
                return;
            };
            // An input it reads that is not known: which is taken is not.
            if condition
                .inputs()
                .iter()
                .any(|name| !values.contains_key(*name))
            {
                return;
            }
            if condition.eval(widths, &values) != 0 {
                self.transitions.insert(transition.id.clone());
                return;
            }
        }
    }
}
