//! The schematic model: what the editor edits and the files hold.
//!
//! A module has three parts. Its **interface** is its parameters and
//! ports. Its **netlist** is its instances and nets, and says what is
//! connected to what. Its **geometry** says where things are drawn. The
//! netlist is the truth; the geometry is a view of it.
//!
//! Everything that can be referred to has a short ID that never changes,
//! so renaming a thing changes one line of its file and nothing else.
//! An ID starts with a letter for its kind: `p` port, `n` net, `u`
//! instance, `w` wire.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::expr::Expr;

pub type Id = String;

#[derive(Copy, Clone, PartialEq, Eq, Debug, Deserialize)]
pub enum Dir {
    In,
    Out,
    InOut,
}

/// A parameter of a module, with the value it has unless an instance
/// gives another.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename = "Param", deny_unknown_fields)]
pub struct ParamDef {
    pub name: String,
    pub default: Expr,
}

/// Which side of the symbol a port's pin is on, where the module is
/// placed as a part: by its direction, inputs on the left and the rest
/// on the right, unless it is put on one side.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Side {
    #[default]
    Auto,
    Left,
    Right,
}

impl Side {
    /// True if a pin of this direction is on the left of the symbol.
    pub fn is_left(self, dir: Dir) -> bool {
        match self {
            Side::Auto => dir == Dir::In,
            Side::Left => true,
            Side::Right => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub id: Id,
    pub name: String,
    pub dir: Dir,
    pub width: Expr,
    /// A file with a port put on a side is in format 3.
    #[serde(default)]
    pub side: Side,
    /// How it is drawn and pressed on the sheet while the module is
    /// simulated. It is a port all the same: in a module that holds this
    /// one, and in Verilog, nothing about it is different. A file with a
    /// port shown another way is in format 4.
    #[serde(default)]
    pub show: Show,
    /// Of an input: the value it has when the simulation starts, if not
    /// 0. Like `show`, it is the simulation's alone. A file with one is
    /// in format 7.
    #[serde(default, deserialize_with = "crate::fsm::some")]
    pub start: Option<u64>,
    /// What it is for, in a line: shown where it is pressed and read
    /// while simulating. A file with one is in format 7.
    #[serde(default)]
    pub note: String,
}

/// Names for the values of a signal of some width, as `mode` of two bits:
/// 0 typed, 1 counted, 2 random. A probe written with them shows the name
/// for a value that has one. Kept in the module whose signals use them;
/// a file with any is in format 7.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename = "Names", deny_unknown_fields)]
pub struct NameSet {
    pub name: String,
    pub width: u64,
    pub values: BTreeMap<u64, String>,
}

/// How a port is shown on the sheet: as a port, or as something to
/// press or to look at while simulating.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Show {
    #[default]
    Plain,
    /// An input of one bit, turned over by a press.
    Switch,
    /// An input of one bit, 1 while it is held down.
    Button,
    /// An input of one bit, a clock as soon as the simulation starts.
    Clock,
    /// An output of one bit, lit when it is 1.
    Lamp,
    /// An output, its value as hex digits.
    Digit,
}

impl Show {
    pub const ALL: [Show; 6] = [
        Show::Plain,
        Show::Switch,
        Show::Button,
        Show::Clock,
        Show::Lamp,
        Show::Digit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Show::Plain => "plain",
            Show::Switch => "switch",
            Show::Button => "button",
            Show::Clock => "clock",
            Show::Lamp => "lamp",
            Show::Digit => "digit",
        }
    }

    /// The ways a port of this direction and width can be shown. `None`
    /// for a width that is not a plain number.
    pub fn for_port(dir: Dir, width: Option<u64>) -> Vec<Show> {
        match (dir, width) {
            (Dir::In, Some(1)) => vec![Show::Plain, Show::Switch, Show::Button, Show::Clock],
            (Dir::Out, Some(1)) => vec![Show::Plain, Show::Lamp, Show::Digit],
            (Dir::Out, Some(_)) => vec![Show::Plain, Show::Digit],
            _ => vec![Show::Plain],
        }
    }
}

/// An instance of a library block or of another module of the project.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename = "Inst", deny_unknown_fields)]
pub struct Instance {
    pub id: Id,
    pub name: String,
    /// The block or module it is an instance of.
    pub of: String,
    /// Parameter values, where they differ from the defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Expr>,
    /// For each connected pin, the ID of the port or net it is on.
    #[serde(default)]
    pub conn: BTreeMap<String, Id>,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub id: Id,
    pub name: String,
    pub width: Expr,
    #[serde(default)]
    pub note: String,
}

/// Where an instance or a port is drawn, on the integer grid.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The ID of the instance or port.
    pub of: Id,
    pub x: i32,
    pub y: i32,
    /// Degrees, in quarter turns: 0, 90, 180 or 270.
    #[serde(default)]
    pub rot: u16,
}

/// A drawn piece of a net: a path of horizontal and vertical segments.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub id: Id,
    /// The ID of the net or port it belongs to.
    pub net: Id,
    pub path: Vec<(i32, i32)>,
    /// True if a person shaped this path, which the router then prefers
    /// to leave alone.
    #[serde(default)]
    pub hand: bool,
}

/// How a probe's value is written in the waveform.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Radix {
    #[default]
    Hex,
    Bin,
    /// Unsigned decimal.
    Dec,
    /// Two's complement decimal.
    Signed,
    /// The name of the operation an `alu` does for the code: `ADD`, `SUB`.
    /// A probe of this is in format 4.
    Op,
    /// The name of the state of a state machine. A probe of this is in
    /// format 6.
    State,
}

/// A signal chosen to be shown in the waveform. The module's probes are
/// in the order their rows are shown in.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub id: Id,
    /// The ID of the port or net it is on: one of this module's, or,
    /// with `via`, of the module at the end of that path.
    pub of: Id,
    #[serde(default)]
    pub radix: Radix,
    /// The IDs of the instances from this module down to the one the
    /// port or net is in. Empty for one of this module's own. Only the
    /// probes of the top module are shown, so a path is from the top.
    /// A file with a probe that has a path is in format 3.
    #[serde(default)]
    pub via: Vec<Id>,
    /// The name of the module's set of names its value is written with,
    /// in place of its radix where the value has a name. A file with one
    /// is in format 7.
    #[serde(default, deserialize_with = "crate::fsm::some")]
    pub names: Option<String>,
}

impl Probe {
    /// True if it is on a port or net of the module it is kept in.
    pub fn is_own(&self) -> bool {
        self.via.is_empty()
    }

    /// What names its signal among all of a design's: the IDs of the
    /// path and of the port or net, joined by `/`.
    pub fn key(&self) -> String {
        let mut key = String::new();
        for step in &self.via {
            key.push_str(step);
            key.push('/');
        }
        key.push_str(&self.of);
        key
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Geometry {
    #[serde(default)]
    pub places: Vec<Place>,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// In the order they are declared, which is the order they are shown.
    #[serde(default)]
    pub params: Vec<ParamDef>,
    /// In the order they are declared, which orders the symbol's pins.
    #[serde(default)]
    pub ports: Vec<Port>,
    #[serde(default)]
    pub instances: Vec<Instance>,
    #[serde(default)]
    pub nets: Vec<Net>,
    /// In the order their rows are shown in. A file with probes is in
    /// format 2.
    #[serde(default)]
    pub probes: Vec<Probe>,
    /// The sets of names for values its probes can be written with.
    #[serde(default)]
    pub names: Vec<NameSet>,
    #[serde(default)]
    pub geometry: Geometry,
    /// What the module is, if it was imported from Verilog and is not a
    /// drawing. It then has ports and nothing else. Such a module is
    /// kept in files of its own, not in a module's file.
    #[serde(skip)]
    pub verilog: Option<crate::verilog::Imported>,
    /// The contents of each memory of the module, by the ID of its
    /// instance: the text of a file of hex words, kept in `memory/` and
    /// named by the module and the instance.
    #[serde(skip)]
    pub memories: BTreeMap<Id, String>,
    /// What the module is, if it is a state machine and not a drawing
    /// of blocks. It then has ports and the machine, and nothing else.
    /// A file with one is in format 6.
    #[serde(default, deserialize_with = "crate::fsm::some")]
    pub fsm: Option<crate::fsm::Fsm>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Project {
    pub name: String,
    /// The module simulation starts from.
    pub top: String,
    pub modules: BTreeMap<String, Module>,
}

impl Project {
    /// The name of a port or net by the way to it from the top: the
    /// names of the instances on a path of their IDs, joined by dots,
    /// and then its own, as `big.calc.sum`. `None` if the path leads
    /// nowhere or there is no such port or net at its end.
    pub fn signal_name(&self, via: &[Id], of: &str) -> Option<String> {
        let mut module = self.modules.get(&self.top)?;
        let mut name = String::new();
        for step in via {
            let instance = module.instances.iter().find(|each| each.id == *step)?;
            name.push_str(&instance.name);
            name.push('.');
            module = self.modules.get(&instance.of)?;
        }
        if of == crate::fsm::STATE && module.fsm.is_some() {
            name.push_str(crate::fsm::state_name(module));
            return Some(name);
        }
        let port = module.ports.iter().find(|port| port.id == of);
        let net = module.nets.iter().find(|net| net.id == of);
        let own = port.map(|port| &port.name).or(net.map(|net| &net.name))?;
        name.push_str(own);
        Some(name)
    }

    /// The states of the machine at the end of a path of instances from
    /// the top, each with its code and name; `None` if that is not a
    /// state machine.
    pub fn state_names(&self, via: &[Id]) -> Option<Vec<(u64, String)>> {
        let mut module = self.modules.get(&self.top)?;
        for step in via {
            let instance = module.instances.iter().find(|each| each.id == *step)?;
            module = self.modules.get(&instance.of)?;
        }
        module.fsm.as_ref().map(crate::fsm::state_names)
    }
}

/// True if `id` is well formed for the kind `kind`: the kind's letter, an
/// underscore, then lower case letters and digits.
pub fn is_id(id: &str, kind: char) -> bool {
    let mut chars = id.chars();
    chars.next() == Some(kind)
        && chars.next() == Some('_')
        && id.len() > 2
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// A new ID of the given kind that `taken` does not hold. `seed` is
/// advanced; the same seed gives the same IDs, which tests rely on, and
/// the editor seeds it from the clock.
pub fn fresh_id(kind: char, seed: &mut u64, taken: &dyn Fn(&str) -> bool) -> Id {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    loop {
        // SplitMix64.
        *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = *seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let tail: String = (0..4)
            .map(|index| ALPHABET[(z >> (index * 5)) as usize & 31] as char)
            .collect();
        let id = format!("{kind}_{tail}");
        if !taken(&id) {
            return id;
        }
    }
}

impl Module {
    /// Every ID in the module.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        let ports = self.ports.iter().map(|port| port.id.as_str());
        let nets = self.nets.iter().map(|net| net.id.as_str());
        let instances = self.instances.iter().map(|instance| instance.id.as_str());
        let wires = self.geometry.wires.iter().map(|wire| wire.id.as_str());
        let probes = self.probes.iter().map(|probe| probe.id.as_str());
        let fsm = self.fsm.iter().flat_map(|fsm| fsm.ids());
        ports
            .chain(nets)
            .chain(instances)
            .chain(wires)
            .chain(probes)
            .chain(fsm)
    }

    /// The module's parameters at their default values. A default that
    /// cannot be worked out is left out.
    pub fn default_params(&self) -> BTreeMap<String, u64> {
        let mut values = BTreeMap::new();
        for param in &self.params {
            if let Ok(value) = param.default.eval(&values) {
                values.insert(param.name.clone(), value);
            }
        }
        values
    }

    /// The width expression of the port or net with this ID.
    pub fn signal_width(&self, id: &str) -> Option<Expr> {
        // The state of a machine, as wide as its code.
        if id == crate::fsm::STATE {
            let fsm = self.fsm.as_ref()?;
            return Some(Expr::Int(u64::from(crate::lower_fsm::codes(fsm).0)));
        }
        let port = self
            .ports
            .iter()
            .find(|port| port.id == id)
            .map(|port| &port.width);
        port.or_else(|| {
            self.nets
                .iter()
                .find(|net| net.id == id)
                .map(|net| &net.width)
        })
        .cloned()
    }

    /// What is wrong with the module by itself, as sentences: malformed
    /// or repeated IDs, repeated names, references to things that are not
    /// there, and geometry that cannot be drawn. An empty list means the
    /// module is well formed; whether it makes a circuit is for lowering
    /// to say.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut seen = BTreeSet::new();
        let mut id = |id: &str, kind: char, what: &str, problems: &mut Vec<String>| {
            if !is_id(id, kind) {
                problems.push(format!("{what} has the ID `{id}`, which should be `{kind}_` and lower case letters or digits"));
            }
            if !seen.insert(id.to_owned()) {
                problems.push(format!("the ID `{id}` is used more than once"));
            }
        };
        for port in &self.ports {
            id(
                &port.id,
                'p',
                &format!("port `{}`", port.name),
                &mut problems,
            );
        }
        for net in &self.nets {
            id(&net.id, 'n', &format!("net `{}`", net.name), &mut problems);
        }
        for instance in &self.instances {
            id(
                &instance.id,
                'u',
                &format!("instance `{}`", instance.name),
                &mut problems,
            );
        }
        for wire in &self.geometry.wires {
            id(&wire.id, 'w', "a wire", &mut problems);
        }
        let mut probed = BTreeSet::new();
        for probe in &self.probes {
            id(&probe.id, 'b', "a probe", &mut problems);
            // One inside an instance is on something of another module:
            // whether that is there is for the project to say.
            if probe.is_own() && self.signal_width(&probe.of).is_none() {
                problems.push(format!(
                    "probe `{}` is on `{}`, which is not a port or net",
                    probe.id, probe.of
                ));
            }
            if !probed.insert(probe.key()) {
                problems.push(format!("`{}` has more than one probe", probe.key()));
            }
        }

        let mut repeated = |what: &str, names: &mut dyn Iterator<Item = &str>| {
            let mut seen = BTreeSet::new();
            for name in names {
                if name.is_empty() {
                    problems.push(format!("a {what} has no name"));
                } else if name.contains('.') {
                    // A dot is what joins the names of a path through
                    // the instances, as `alu.adder.carry`.
                    problems.push(format!(
                        "the {what} name `{name}` has a dot in it, which a name may not"
                    ));
                } else if !seen.insert(name) {
                    problems.push(format!("the {what} name `{name}` is used more than once"));
                }
            }
        };
        repeated(
            "parameter",
            &mut self.params.iter().map(|param| param.name.as_str()),
        );
        // A port and a net are both signals, and share one space of names.
        let signals = self.ports.iter().map(|port| port.name.as_str());
        repeated(
            "port or net",
            &mut signals.chain(self.nets.iter().map(|net| net.name.as_str())),
        );
        repeated(
            "instance",
            &mut self.instances.iter().map(|instance| instance.name.as_str()),
        );

        for instance in &self.instances {
            for (pin, signal) in &instance.conn {
                if self.signal_width(signal).is_none() {
                    problems.push(format!(
                        "pin `{pin}` of instance `{}` is connected to `{signal}`, which is not a port or net",
                        instance.name
                    ));
                }
            }
        }

        let mut placed = BTreeSet::new();
        for place in &self.geometry.places {
            let known = self.ports.iter().any(|port| port.id == place.of)
                || self
                    .instances
                    .iter()
                    .any(|instance| instance.id == place.of);
            if !known {
                problems.push(format!(
                    "a place is given for `{}`, which is not a port or instance",
                    place.of
                ));
            }
            if !placed.insert(&place.of) {
                problems.push(format!("`{}` is given a place more than once", place.of));
            }
            if !matches!(place.rot, 0 | 90 | 180 | 270) {
                problems.push(format!(
                    "`{}` is turned {} degrees; only quarter turns are drawn",
                    place.of, place.rot
                ));
            }
        }
        for wire in &self.geometry.wires {
            if self.signal_width(&wire.net).is_none() {
                problems.push(format!(
                    "wire `{}` belongs to `{}`, which is not a port or net",
                    wire.id, wire.net
                ));
            }
            if wire.path.len() < 2 {
                problems.push(format!("wire `{}` has fewer than two points", wire.id));
            }
            for pair in wire.path.windows(2) {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                if (x0 != x1) == (y0 != y1) {
                    problems.push(format!(
                        "wire `{}` goes from ({x0}, {y0}) to ({x1}, {y1}), which is neither horizontal nor vertical",
                        wire.id
                    ));
                }
            }
        }
        if let Some(fsm) = &self.fsm {
            problems.extend(crate::fsm::problems(self, fsm, &mut seen));
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_have_a_kind_and_a_tail() {
        assert!(is_id("u_k3f9", 'u'));
        assert!(is_id("p_clk", 'p'));
        for bad in ["u_", "uk3f9", "n_k3f9", "u_K3F9", "u_k3-9", ""] {
            assert!(!is_id(bad, 'u'), "{bad}");
        }
    }

    #[test]
    fn fresh_ids_are_new_and_repeatable() {
        let mut taken: Vec<Id> = Vec::new();
        let mut seed = 7;
        for _ in 0..2000 {
            let id = fresh_id('u', &mut seed, &|id| taken.iter().any(|each| each == id));
            assert!(is_id(&id, 'u') && id.len() == 6, "{id}");
            taken.push(id);
        }
        let mut again = 7;
        assert_eq!(fresh_id('u', &mut again, &|_| false), taken[0]);
    }

    #[test]
    fn problems_are_found() {
        let port = |id: &str, name: &str| Port {
            id: id.into(),
            name: name.into(),
            dir: Dir::In,
            width: 1.into(),
            side: Default::default(),
            show: Default::default(),
            note: String::new(),
            start: None,
        };
        let net = |id: &str, name: &str| Net {
            id: id.into(),
            name: name.into(),
            width: 8.into(),
            note: String::new(),
        };
        let good = Module {
            name: "m".into(),
            ports: vec![port("p_a", "a")],
            nets: vec![net("n_x", "x")],
            instances: vec![Instance {
                id: "u_1".into(),
                name: "inv".into(),
                of: "not".into(),
                params: BTreeMap::new(),
                conn: BTreeMap::from([("A".into(), "p_a".into()), ("Y".into(), "n_x".into())]),
                note: String::new(),
            }],
            geometry: Geometry {
                places: vec![Place {
                    of: "u_1".into(),
                    x: 4,
                    y: 4,
                    rot: 90,
                }],
                wires: vec![Wire {
                    id: "w_1".into(),
                    net: "n_x".into(),
                    path: vec![(6, 4), (9, 4), (9, 7)],
                    hand: false,
                }],
            },
            ..Module::default()
        };
        assert_eq!(good.problems(), Vec::<String>::new());

        let has = |module: &Module, wanted: &str| {
            let problems = module.problems();
            assert!(
                problems.iter().any(|problem| problem.contains(wanted)),
                "no `{wanted}` in {problems:?}"
            );
        };
        let mut bad = good.clone();
        bad.nets.push(net("n_x", "a"));
        has(&bad, "the ID `n_x` is used more than once");
        has(&bad, "the port or net name `a` is used more than once");
        let mut bad = good.clone();
        bad.ports[0].id = "a".into();
        has(&bad, "port `a` has the ID `a`");
        has(
            &bad,
            "pin `A` of instance `inv` is connected to `p_a`, which is not a port or net",
        );
        let mut bad = good.clone();
        bad.geometry.places[0].rot = 45;
        bad.geometry.places.push(Place {
            of: "u_9".into(),
            x: 0,
            y: 0,
            rot: 0,
        });
        has(&bad, "turned 45 degrees");
        has(&bad, "a place is given for `u_9`");
        let mut bad = good.clone();
        bad.geometry.wires[0].path = vec![(0, 0), (3, 4)];
        bad.geometry.wires[0].net = "n_gone".into();
        has(
            &bad,
            "from (0, 0) to (3, 4), which is neither horizontal nor vertical",
        );
        has(&bad, "wire `w_1` belongs to `n_gone`");
        let mut bad = good;
        bad.geometry.wires[0].path = vec![(1, 1), (1, 1)];
        has(&bad, "neither horizontal nor vertical");
    }
}
