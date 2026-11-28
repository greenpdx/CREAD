//! What can be found out about a state machine by trying it: in each
//! state, on each value of the inputs it reads, which transition is
//! taken, where it goes, and what the outputs are. From that: the states
//! that cannot be reached, the transitions never taken, the states the
//! machine cannot leave or cannot come back to its start from, where in
//! each state no transition is taken, and the states that are the same.
//!
//! The inputs are tried every way there is when they are 12 bits or
//! fewer together; else 4,096 ways at random, with all 0 and all 1, and
//! what is found is said to be for those.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::cond::{Cond, parse};
use crate::fsm::Fsm;
use crate::model::{Dir, Id, Module};

/// The most bits of input tried every way.
pub const EVERY_WAY: u32 = 12;
/// How many ways are tried at random beyond that.
pub const AT_RANDOM: usize = 4096;

/// What is found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Analysis {
    /// True if the inputs were tried every way, and what is found holds
    /// for every value of them.
    pub every_way: bool,
    /// How many ways the inputs were tried.
    pub ways: usize,
    /// States the machine never reaches from its start.
    pub unreachable: Vec<Id>,
    /// Transitions never taken: those before them out of their state
    /// are taken wherever they would be.
    pub dead: Vec<Id>,
    /// Transitions whose condition is never 1.
    pub never: Vec<Id>,
    /// States the machine, once in, never leaves but by its reset.
    pub stuck: Vec<Id>,
    /// States it can leave, but from which it never comes back to its
    /// start, or to a state that is the same as its start, but by its
    /// reset.
    pub no_way_back: Vec<Id>,
    /// For each state with transitions out: in how many of the ways
    /// tried none is taken and it stays, and the first such way, as
    /// `name=value` of each input read.
    pub stays: BTreeMap<Id, (usize, String)>,
    /// States that are the same: the same outputs on every input, and
    /// going to states that are the same. Each group in the order of the
    /// states. Found only when the inputs were tried every way.
    pub same: Vec<Vec<Id>>,
    /// The inputs read, by name and width, in order of name; each way
    /// they were tried; the outputs by name and width; and in each state
    /// on each way, the number of the state it goes to and the value of
    /// each output.
    pub read: Vec<(String, u32)>,
    pub values: Vec<BTreeMap<String, u64>>,
    pub outputs: Vec<(String, u32)>,
    pub goes: Vec<Vec<usize>>,
    pub shows: Vec<Vec<Vec<u64>>>,
}

/// SplitMix64, for the ways tried at random: the same every time.
fn next(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Tries a machine; `None` if a condition or value cannot be read, which
/// its problems say.
pub fn analyse(module: &Module, fsm: &Fsm) -> Option<Analysis> {
    let params = module.default_params();
    let width = |port: &crate::model::Port| {
        port.width
            .eval(&params)
            .ok()
            .and_then(|width| u32::try_from(width).ok())
    };
    let clock = module
        .ports
        .iter()
        .find(|port| port.id == fsm.clock)
        .map(|port| port.name.clone());
    let widths: BTreeMap<String, u32> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::In)
        .filter_map(|port| Some((port.name.clone(), width(port)?)))
        .collect();
    let read = |text: &str| -> Option<Cond> {
        match text.trim() {
            "" => Some(Cond::Number(1, 1)),
            text => parse(text).ok().filter(|cond| cond.width(&widths).is_ok()),
        }
    };
    let conditions: Vec<Cond> = fsm
        .transitions
        .iter()
        .map(|each| read(&each.when))
        .collect::<Option<_>>()?;
    let outputs: Vec<(Id, u32)> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::Out)
        .filter_map(|port| Some((port.id.clone(), width(port)?)))
        .collect();
    let value = |set: &BTreeMap<Id, String>, id: &Id| set.get(id).map(|text| read(text));
    // Every value written, read once.
    let mut values: BTreeMap<String, Cond> = BTreeMap::new();
    let sets = fsm
        .states
        .iter()
        .map(|state| &state.outputs)
        .chain(fsm.transitions.iter().map(|each| &each.outputs))
        .chain([&fsm.defaults]);
    for set in sets {
        for (id, text) in set {
            values.insert(text.clone(), value(set, id)??);
        }
    }

    // The inputs the machine reads, and the ways to try them.
    let mut read_names: BTreeSet<String> = BTreeSet::new();
    for cond in conditions.iter().chain(values.values()) {
        read_names.extend(cond.inputs().into_iter().map(str::to_owned));
    }
    read_names.retain(|name| Some(name) != clock.as_ref());
    let read_inputs: Vec<(String, u32)> = read_names
        .iter()
        .filter_map(|name| Some((name.clone(), *widths.get(name)?)))
        .collect();
    let bits: u32 = read_inputs.iter().map(|(_, width)| width).sum();
    let every_way = bits <= EVERY_WAY;
    let mask = |width: u32| {
        if width >= 64 {
            u64::MAX
        } else {
            (1u64 << width) - 1
        }
    };
    let ways: Vec<BTreeMap<String, u64>> = if every_way {
        (0..1u64 << bits)
            .map(|number| {
                let mut shift = 0;
                read_inputs
                    .iter()
                    .map(|(name, width)| {
                        let value = (number >> shift) & mask(*width);
                        shift += width;
                        (name.clone(), value)
                    })
                    .collect()
            })
            .collect()
    } else {
        let mut seed = 1;
        let mut ways: Vec<BTreeMap<String, u64>> = [0u64, u64::MAX]
            .iter()
            .map(|all| {
                read_inputs
                    .iter()
                    .map(|(name, width)| (name.clone(), all & mask(*width)))
                    .collect()
            })
            .collect();
        for _ in 0..AT_RANDOM {
            ways.push(
                read_inputs
                    .iter()
                    .map(|(name, width)| (name.clone(), next(&mut seed) & mask(*width)))
                    .collect(),
            );
        }
        ways
    };
    let written = |way: &BTreeMap<String, u64>| {
        let parts: Vec<String> = way
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        parts.join(" ")
    };

    // In each state, on each way: the transition taken, where it goes,
    // and the outputs.
    let count = fsm.states.len();
    let index: BTreeMap<&str, usize> = fsm
        .states
        .iter()
        .enumerate()
        .map(|(n, s)| (s.id.as_str(), n))
        .collect();
    let mut taken = vec![vec![None; ways.len()]; count];
    let mut goes = vec![vec![0usize; ways.len()]; count];
    let mut shows: Vec<Vec<Vec<u64>>> = vec![vec![Vec::new(); ways.len()]; count];
    for (s, state) in fsm.states.iter().enumerate() {
        let out: Vec<usize> = (0..fsm.transitions.len())
            .filter(|t| fsm.transitions[*t].from == state.id)
            .collect();
        for (w, way) in ways.iter().enumerate() {
            let first = out
                .iter()
                .copied()
                .find(|t| conditions[*t].eval(&widths, way) != 0);
            taken[s][w] = first;
            goes[s][w] = first.map_or(s, |t| index[fsm.transitions[t].to.as_str()]);
            shows[s][w] = outputs
                .iter()
                .map(|(id, bits)| {
                    let text = first
                        .and_then(|t| fsm.transitions[t].outputs.get(id))
                        .or_else(|| state.outputs.get(id))
                        .or_else(|| fsm.defaults.get(id));
                    text.map_or(0, |text| values[text].eval(&widths, way) & mask(*bits))
                })
                .collect();
        }
    }

    let reach = |from: usize| {
        let mut seen = vec![false; count];
        let mut queue = VecDeque::from([from]);
        seen[from] = true;
        while let Some(s) = queue.pop_front() {
            for &to in &goes[s] {
                if !seen[to] {
                    seen[to] = true;
                    queue.push_back(to);
                }
            }
        }
        seen
    };
    let start = index.get(fsm.start.as_str()).copied()?;
    let from_start = reach(start);
    let names: BTreeMap<&str, &str> = module
        .ports
        .iter()
        .map(|port| (port.id.as_str(), port.name.as_str()))
        .collect();
    let mut analysis = Analysis {
        every_way,
        ways: ways.len(),
        read: read_inputs.clone(),
        outputs: outputs
            .iter()
            .map(|(id, bits)| (names[id.as_str()].to_owned(), *bits))
            .collect(),
        ..Analysis::default()
    };
    for (s, state) in fsm.states.iter().enumerate() {
        if !from_start[s] {
            analysis.unreachable.push(state.id.clone());
            continue;
        }
        if goes[s].iter().all(|to| *to == s) {
            // One alone, with nothing to leave for, is not stuck.
            if count > 1 {
                analysis.stuck.push(state.id.clone());
            }
        } else if !reach(s)[start] {
            analysis.no_way_back.push(state.id.clone());
        }
        if fsm.out_of(&state.id).next().is_some() {
            let staying: Vec<usize> = (0..ways.len()).filter(|w| taken[s][*w].is_none()).collect();
            if let Some(first) = staying.first() {
                analysis
                    .stays
                    .insert(state.id.clone(), (staying.len(), written(&ways[*first])));
            }
        }
    }
    for (t, transition) in fsm.transitions.iter().enumerate() {
        let s = index[transition.from.as_str()];
        if !taken[s].contains(&Some(t)) {
            match ways.iter().any(|way| conditions[t].eval(&widths, way) != 0) {
                true => analysis.dead.push(transition.id.clone()),
                false => analysis.never.push(transition.id.clone()),
            }
        }
    }

    // The same states: split by what they show on each way, then again
    // by which group each goes to on each way, until nothing splits.
    if every_way {
        let mut group: Vec<usize> = {
            let mut kinds: Vec<&Vec<Vec<u64>>> = Vec::new();
            (0..count)
                .map(|s| match kinds.iter().position(|kind| **kind == shows[s]) {
                    Some(kind) => kind,
                    None => {
                        kinds.push(&shows[s]);
                        kinds.len() - 1
                    }
                })
                .collect()
        };
        loop {
            let keys: Vec<(usize, Vec<usize>)> = (0..count)
                .map(|s| (group[s], goes[s].iter().map(|to| group[*to]).collect()))
                .collect();
            let mut kinds: Vec<&(usize, Vec<usize>)> = Vec::new();
            let next: Vec<usize> = keys
                .iter()
                .map(|key| match kinds.iter().position(|kind| *kind == key) {
                    Some(kind) => kind,
                    None => {
                        kinds.push(key);
                        kinds.len() - 1
                    }
                })
                .collect();
            let settled = next.iter().max() == group.iter().max();
            group = next;
            if settled {
                break;
            }
        }
        let mut groups: BTreeMap<usize, Vec<Id>> = BTreeMap::new();
        for (s, state) in fsm.states.iter().enumerate() {
            groups.entry(group[s]).or_default().push(state.id.clone());
        }
        analysis.same = groups.into_values().filter(|each| each.len() > 1).collect();
        // Coming back to a state that is the same as the start is coming
        // back to the start.
        let like_start: Vec<usize> = (0..count).filter(|s| group[*s] == group[start]).collect();
        analysis.no_way_back.retain(|id| {
            let seen = reach(index[id.as_str()]);
            !like_start.iter().any(|s| seen[*s])
        });
    }
    analysis.values = ways;
    analysis.goes = goes;
    analysis.shows = shows;
    Some(analysis)
}
