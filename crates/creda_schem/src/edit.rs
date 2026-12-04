//! Editing a module: commands, and a document that can undo them.
//!
//! Every change to a module is a [`Command`]. Applying one gives back the
//! command that undoes it exactly, so undo and redo are lists of commands
//! and nothing else. The editor's gestures are built from these; nothing
//! edits a module directly.
//!
//! A [`Document`] applies commands in groups, one group for one thing the
//! user did. A group is all or nothing. After it, the module must be well
//! formed and its drawing must agree with its netlist, or the whole group
//! is taken back and refused. So no sequence of edits can leave a module
//! in which the drawing shows a connection that is not there.

use crate::expr::Expr;
use crate::geometry::disagreements;
use crate::model::{
    Dir, Id, Instance, Module, Net, ParamDef, Place, Port, Probe, Radix, Show, Side, Wire,
};
use crate::symbol::Symbols;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    /// Adds a port at `index` in the port order.
    AddPort {
        index: usize,
        port: Port,
    },
    /// Removes a port that nothing is connected to and no wire is on.
    RemovePort {
        id: Id,
    },
    AddNet {
        net: Net,
    },
    /// Removes a net that nothing is connected to and no wire is on.
    RemoveNet {
        id: Id,
    },
    /// Adds an instance, with whatever connections it carries.
    AddInstance {
        instance: Instance,
    },
    RemoveInstance {
        id: Id,
    },
    /// Connects a pin that is not connected.
    Connect {
        instance: Id,
        pin: String,
        signal: Id,
    },
    Disconnect {
        instance: Id,
        pin: String,
    },
    /// Puts a port or instance at a place and rotation, or with `None`
    /// takes it off the sheet.
    SetPlace {
        of: Id,
        place: Option<(i32, i32, u16)>,
    },
    AddWire {
        wire: Wire,
    },
    RemoveWire {
        id: Id,
    },
    /// Reshapes a wire.
    SetPath {
        id: Id,
        path: Vec<(i32, i32)>,
        hand: bool,
    },
    /// Makes one net of two: everything on `absorb`, which must be a net,
    /// moves to `keep`, and `absorb` is removed.
    MergeNets {
        keep: Id,
        absorb: Id,
    },
    /// Makes two nets of one: creates `net`, and moves the listed pins
    /// and wires to it from `from`.
    SplitNet {
        from: Id,
        net: Net,
        pins: Vec<(Id, String)>,
        wires: Vec<Id>,
    },
    /// Renames a port, net or instance.
    Rename {
        id: Id,
        name: String,
    },
    /// Sets the width of a port or net.
    SetWidth {
        id: Id,
        width: Expr,
    },
    SetDir {
        port: Id,
        dir: Dir,
    },
    /// Gives an instance a parameter value, or with `None` returns it to
    /// its default.
    SetParam {
        instance: Id,
        name: String,
        value: Option<Expr>,
    },
    /// Sets the note of an instance or net, or with `None` of the module.
    SetNote {
        id: Option<Id>,
        note: String,
    },
    /// Sets the module's own parameters, all of them, in order.
    SetModuleParams {
        params: Vec<ParamDef>,
    },
    /// Moves a port to `index` in the order of the ports, which is the
    /// order of the pins down each side of the module's symbol.
    MovePort {
        id: Id,
        index: usize,
    },
    /// Puts a port's pin on a side of the module's symbol.
    SetSide {
        port: Id,
        side: Side,
    },
    /// Shows a port as a switch, a lamp and the like, or as a port.
    SetShow {
        port: Id,
        show: Show,
    },
    /// Gives an input the value it has when the simulation starts, or
    /// takes it away (it starts at 0).
    SetStart {
        port: Id,
        start: Option<u64>,
    },
    /// Sets the module's sets of names for values, all of them.
    SetNames {
        names: Vec<crate::model::NameSet>,
    },
    /// Writes a probe's value with one of the module's sets of names, or
    /// with its radix alone.
    SetProbeNames {
        probe: Id,
        names: Option<String>,
    },
    /// Gives the module another name. Whoever does this sees to what
    /// uses the module by its name: the instances of it, and its file.
    SetModuleName {
        name: String,
    },
    /// Makes an instance an instance of something else, by name. Its
    /// parameters and connections stay.
    SetOf {
        instance: Id,
        of: String,
    },
    /// Makes the module this one, whole: for a change that is worked
    /// out all at once, as making a block of part of it is. It is
    /// undone by the module it was.
    Become {
        module: Box<Module>,
    },
    /// Adds a probe at `index` in the order of the waveform's rows.
    AddProbe {
        index: usize,
        probe: Probe,
    },
    RemoveProbe {
        id: Id,
    },
    /// Moves a probe to `index` in the order of the rows.
    MoveProbe {
        id: Id,
        index: usize,
    },
    SetRadix {
        probe: Id,
        radix: Radix,
    },
}

/// Where a new record with this key belongs in a list kept in key order.
fn position<T>(list: &[T], key: &str, key_of: impl Fn(&T) -> &str) -> usize {
    list.partition_point(|each| key_of(each) < key)
}

fn port_mut<'a>(module: &'a mut Module, id: &str) -> Option<&'a mut Port> {
    module.ports.iter_mut().find(|port| port.id == id)
}

fn net_mut<'a>(module: &'a mut Module, id: &str) -> Option<&'a mut Net> {
    module.nets.iter_mut().find(|net| net.id == id)
}

fn instance_mut<'a>(module: &'a mut Module, id: &str) -> Result<&'a mut Instance, String> {
    let found = module
        .instances
        .iter_mut()
        .find(|instance| instance.id == id);
    found.ok_or_else(|| format!("there is no instance `{id}`"))
}

fn wire_mut<'a>(module: &'a mut Module, id: &str) -> Result<&'a mut Wire, String> {
    let found = module.geometry.wires.iter_mut().find(|wire| wire.id == id);
    found.ok_or_else(|| format!("there is no wire `{id}`"))
}

/// What still uses a port or net, if anything does.
fn in_use(module: &Module, id: &str) -> Result<(), String> {
    if let Some(instance) = module
        .instances
        .iter()
        .find(|instance| instance.conn.values().any(|signal| signal == id))
    {
        return Err(format!(
            "`{id}` is still connected to instance `{}`",
            instance.name
        ));
    }
    if module.geometry.wires.iter().any(|wire| wire.net == id) {
        return Err(format!("`{id}` still has wires"));
    }
    let probed = |probe: &Probe| probe.is_own() && probe.of == id;
    match module.probes.iter().any(probed) {
        true => Err(format!("`{id}` still has a probe")),
        false => Ok(()),
    }
}

impl Module {
    /// Puts the lists that have no meaningful order into the order the
    /// file has them in, so that two modules that hold the same things
    /// are equal. Commands keep them so.
    pub fn normalize(&mut self) {
        self.instances.sort_by(|a, b| a.id.cmp(&b.id));
        self.nets.sort_by(|a, b| a.id.cmp(&b.id));
        self.geometry.places.sort_by(|a, b| a.of.cmp(&b.of));
        self.geometry.wires.sort_by(|a, b| a.id.cmp(&b.id));
    }

    /// Applies one command, and returns the command that undoes it. On an
    /// error the module is unchanged. This checks only that the command
    /// makes sense, that what it names is there; whether the result is a
    /// sound module is for [`Document::apply`] to judge.
    pub fn apply(&mut self, command: &Command) -> Result<Command, String> {
        let fresh = |module: &Module, id: &str| match module.ids().any(|each| each == id) {
            true => Err(format!("the ID `{id}` is already in use")),
            false => Ok(()),
        };
        let signal = |module: &Module, id: &str| match module.signal_width(id) {
            Some(_) => Ok(()),
            None => Err(format!("there is no port or net `{id}`")),
        };
        match command {
            Command::AddPort { index, port } => {
                fresh(self, &port.id)?;
                if *index > self.ports.len() {
                    return Err(format!("there is no port position {index}"));
                }
                self.ports.insert(*index, port.clone());
                Ok(Command::RemovePort {
                    id: port.id.clone(),
                })
            }
            Command::RemovePort { id } => {
                let index = self
                    .ports
                    .iter()
                    .position(|port| port.id == *id)
                    .ok_or(format!("there is no port `{id}`"))?;
                in_use(self, id)?;
                if self.geometry.places.iter().any(|place| place.of == *id) {
                    return Err(format!("port `{id}` is still on the sheet"));
                }
                Ok(Command::AddPort {
                    index,
                    port: self.ports.remove(index),
                })
            }
            Command::AddNet { net } => {
                fresh(self, &net.id)?;
                let at = position(&self.nets, &net.id, |net| &net.id);
                self.nets.insert(at, net.clone());
                Ok(Command::RemoveNet { id: net.id.clone() })
            }
            Command::RemoveNet { id } => {
                let index = self
                    .nets
                    .iter()
                    .position(|net| net.id == *id)
                    .ok_or(format!("there is no net `{id}`"))?;
                in_use(self, id)?;
                Ok(Command::AddNet {
                    net: self.nets.remove(index),
                })
            }
            Command::AddInstance { instance } => {
                fresh(self, &instance.id)?;
                for target in instance.conn.values() {
                    signal(self, target)?;
                }
                let at = position(&self.instances, &instance.id, |instance| &instance.id);
                self.instances.insert(at, instance.clone());
                Ok(Command::RemoveInstance {
                    id: instance.id.clone(),
                })
            }
            Command::RemoveInstance { id } => {
                let index = self
                    .instances
                    .iter()
                    .position(|instance| instance.id == *id);
                let index = index.ok_or(format!("there is no instance `{id}`"))?;
                if self.geometry.places.iter().any(|place| place.of == *id) {
                    return Err(format!("instance `{id}` is still on the sheet"));
                }
                if self
                    .probes
                    .iter()
                    .any(|probe| probe.via.first() == Some(id))
                {
                    return Err(format!("instance `{id}` still has probes inside it"));
                }
                Ok(Command::AddInstance {
                    instance: self.instances.remove(index),
                })
            }
            Command::Connect {
                instance,
                pin,
                signal: target,
            } => {
                signal(self, target)?;
                let found = instance_mut(self, instance)?;
                if found.conn.contains_key(pin) {
                    return Err(format!(
                        "pin `{pin}` of `{}` is already connected",
                        found.name
                    ));
                }
                found.conn.insert(pin.clone(), target.clone());
                Ok(Command::Disconnect {
                    instance: instance.clone(),
                    pin: pin.clone(),
                })
            }
            Command::Disconnect { instance, pin } => {
                let found = instance_mut(self, instance)?;
                let was = found
                    .conn
                    .remove(pin)
                    .ok_or(format!("pin `{pin}` of `{}` is not connected", found.name))?;
                Ok(Command::Connect {
                    instance: instance.clone(),
                    pin: pin.clone(),
                    signal: was,
                })
            }
            Command::SetPlace { of, place } => {
                let known = self.ports.iter().any(|port| port.id == *of)
                    || self.instances.iter().any(|instance| instance.id == *of);
                if !known {
                    return Err(format!("there is no port or instance `{of}`"));
                }
                let places = &mut self.geometry.places;
                let at = places.iter().position(|each| each.of == *of);
                let before = at.map(|at| (places[at].x, places[at].y, places[at].rot));
                match (at, place) {
                    (Some(at), Some((x, y, rot))) => {
                        (places[at].x, places[at].y, places[at].rot) = (*x, *y, *rot)
                    }
                    (Some(at), None) => {
                        places.remove(at);
                    }
                    (None, Some((x, y, rot))) => {
                        let at = position(places, of, |place| &place.of);
                        places.insert(
                            at,
                            Place {
                                of: of.clone(),
                                x: *x,
                                y: *y,
                                rot: *rot,
                            },
                        );
                    }
                    (None, None) => {}
                }
                Ok(Command::SetPlace {
                    of: of.clone(),
                    place: before,
                })
            }
            Command::AddWire { wire } => {
                fresh(self, &wire.id)?;
                signal(self, &wire.net)?;
                let at = position(&self.geometry.wires, &wire.id, |wire| &wire.id);
                self.geometry.wires.insert(at, wire.clone());
                Ok(Command::RemoveWire {
                    id: wire.id.clone(),
                })
            }
            Command::RemoveWire { id } => {
                let wires = &mut self.geometry.wires;
                let index = wires
                    .iter()
                    .position(|wire| wire.id == *id)
                    .ok_or(format!("there is no wire `{id}`"))?;
                Ok(Command::AddWire {
                    wire: wires.remove(index),
                })
            }
            Command::SetPath { id, path, hand } => {
                let wire = wire_mut(self, id)?;
                let before = Command::SetPath {
                    id: id.clone(),
                    path: wire.path.clone(),
                    hand: wire.hand,
                };
                (wire.path, wire.hand) = (path.clone(), *hand);
                Ok(before)
            }
            Command::MergeNets { keep, absorb } => {
                signal(self, keep)?;
                let index = self.nets.iter().position(|net| net.id == *absorb);
                let index = index.ok_or(format!("there is no net `{absorb}`"))?;
                if keep == absorb {
                    return Err("a net cannot be merged with itself".into());
                }
                if self
                    .probes
                    .iter()
                    .any(|probe| probe.is_own() && probe.of == *absorb)
                {
                    return Err(format!("`{absorb}` still has a probe"));
                }
                let mut pins = Vec::new();
                for instance in &mut self.instances {
                    for (pin, target) in instance
                        .conn
                        .iter_mut()
                        .filter(|(_, target)| *target == absorb)
                    {
                        *target = keep.clone();
                        pins.push((instance.id.clone(), pin.clone()));
                    }
                }
                let mut wires = Vec::new();
                for wire in self
                    .geometry
                    .wires
                    .iter_mut()
                    .filter(|wire| wire.net == *absorb)
                {
                    wire.net = keep.clone();
                    wires.push(wire.id.clone());
                }
                Ok(Command::SplitNet {
                    from: keep.clone(),
                    net: self.nets.remove(index),
                    pins,
                    wires,
                })
            }
            Command::SplitNet {
                from,
                net,
                pins,
                wires,
            } => {
                fresh(self, &net.id)?;
                signal(self, from)?;
                // Everything named must be on `from` before anything moves.
                for (instance, pin) in pins {
                    let found = self.instances.iter().find(|each| each.id == *instance);
                    if found.and_then(|found| found.conn.get(pin)) != Some(from) {
                        return Err(format!("pin `{pin}` of `{instance}` is not on `{from}`"));
                    }
                }
                for id in wires {
                    if !self
                        .geometry
                        .wires
                        .iter()
                        .any(|wire| wire.id == *id && wire.net == *from)
                    {
                        return Err(format!("wire `{id}` is not on `{from}`"));
                    }
                }
                for (instance, pin) in pins {
                    instance_mut(self, instance)?
                        .conn
                        .insert(pin.clone(), net.id.clone());
                }
                for id in wires {
                    wire_mut(self, id)?.net = net.id.clone();
                }
                let at = position(&self.nets, &net.id, |net| &net.id);
                self.nets.insert(at, net.clone());
                Ok(Command::MergeNets {
                    keep: from.clone(),
                    absorb: net.id.clone(),
                })
            }
            Command::Rename { id, name } => {
                let slot = if let Some(port) = port_mut(self, id) {
                    &mut port.name
                } else if self.nets.iter().any(|net| net.id == *id) {
                    &mut net_mut(self, id).expect("just found").name
                } else {
                    &mut instance_mut(self, id)
                        .map_err(|_| format!("there is nothing with the ID `{id}` to rename"))?
                        .name
                };
                let before = std::mem::replace(slot, name.clone());
                Ok(Command::Rename {
                    id: id.clone(),
                    name: before,
                })
            }
            Command::SetWidth { id, width } => {
                let slot = if let Some(port) = port_mut(self, id) {
                    &mut port.width
                } else {
                    &mut net_mut(self, id)
                        .ok_or(format!("there is no port or net `{id}`"))?
                        .width
                };
                let before = std::mem::replace(slot, width.clone());
                Ok(Command::SetWidth {
                    id: id.clone(),
                    width: before,
                })
            }
            Command::SetDir { port, dir } => {
                let found = port_mut(self, port).ok_or(format!("there is no port `{port}`"))?;
                let before = std::mem::replace(&mut found.dir, *dir);
                Ok(Command::SetDir {
                    port: port.clone(),
                    dir: before,
                })
            }
            Command::SetParam {
                instance,
                name,
                value,
            } => {
                let found = instance_mut(self, instance)?;
                let before = match value {
                    Some(value) => found.params.insert(name.clone(), value.clone()),
                    None => found.params.remove(name),
                };
                Ok(Command::SetParam {
                    instance: instance.clone(),
                    name: name.clone(),
                    value: before,
                })
            }
            Command::SetNote { id, note } => {
                let slot = match id {
                    None => &mut self.note,
                    Some(id) if self.ports.iter().any(|port| port.id == *id) => {
                        &mut port_mut(self, id).expect("just found").note
                    }
                    Some(id) if self.nets.iter().any(|net| net.id == *id) => {
                        &mut net_mut(self, id).expect("just found").note
                    }
                    Some(id) => {
                        &mut instance_mut(self, id)
                            .map_err(|_| format!("there is no net or instance `{id}`"))?
                            .note
                    }
                };
                let before = std::mem::replace(slot, note.clone());
                Ok(Command::SetNote {
                    id: id.clone(),
                    note: before,
                })
            }
            Command::AddProbe { index, probe } => {
                fresh(self, &probe.id)?;
                // One inside an instance is on something of another
                // module; one of this module's own must be there.
                match probe.via.first() {
                    None => {
                        signal(self, &probe.of)?;
                    }
                    Some(first) => {
                        instance_mut(self, first)?;
                    }
                }
                if *index > self.probes.len() {
                    return Err(format!("there is no probe position {index}"));
                }
                self.probes.insert(*index, probe.clone());
                Ok(Command::RemoveProbe {
                    id: probe.id.clone(),
                })
            }
            Command::RemoveProbe { id } => {
                let index = self.probes.iter().position(|probe| probe.id == *id);
                let index = index.ok_or(format!("there is no probe `{id}`"))?;
                Ok(Command::AddProbe {
                    index,
                    probe: self.probes.remove(index),
                })
            }
            Command::MoveProbe { id, index } => {
                let from = self.probes.iter().position(|probe| probe.id == *id);
                let from = from.ok_or(format!("there is no probe `{id}`"))?;
                if *index >= self.probes.len() {
                    return Err(format!("there is no probe position {index}"));
                }
                let probe = self.probes.remove(from);
                self.probes.insert(*index, probe);
                Ok(Command::MoveProbe {
                    id: id.clone(),
                    index: from,
                })
            }
            Command::SetRadix { probe, radix } => {
                let found = self.probes.iter_mut().find(|each| each.id == *probe);
                let found = found.ok_or(format!("there is no probe `{probe}`"))?;
                let before = std::mem::replace(&mut found.radix, *radix);
                Ok(Command::SetRadix {
                    probe: probe.clone(),
                    radix: before,
                })
            }
            Command::SetModuleParams { params } => {
                let before = std::mem::replace(&mut self.params, params.clone());
                Ok(Command::SetModuleParams { params: before })
            }
            Command::MovePort { id, index } => {
                let from = self.ports.iter().position(|port| port.id == *id);
                let from = from.ok_or(format!("there is no port `{id}`"))?;
                if *index >= self.ports.len() {
                    return Err(format!("there is no place {index} among the ports"));
                }
                let port = self.ports.remove(from);
                self.ports.insert(*index, port);
                Ok(Command::MovePort {
                    id: id.clone(),
                    index: from,
                })
            }
            Command::SetSide { port, side } => {
                let found = port_mut(self, port).ok_or(format!("there is no port `{port}`"))?;
                let before = std::mem::replace(&mut found.side, *side);
                Ok(Command::SetSide {
                    port: port.clone(),
                    side: before,
                })
            }
            Command::SetShow { port, show } => {
                let found = port_mut(self, port).ok_or(format!("there is no port `{port}`"))?;
                let before = std::mem::replace(&mut found.show, *show);
                Ok(Command::SetShow {
                    port: port.clone(),
                    show: before,
                })
            }
            Command::SetStart { port, start } => {
                let found = port_mut(self, port).ok_or(format!("there is no port `{port}`"))?;
                let before = std::mem::replace(&mut found.start, *start);
                Ok(Command::SetStart {
                    port: port.clone(),
                    start: before,
                })
            }
            Command::SetNames { names } => {
                let before = std::mem::replace(&mut self.names, names.clone());
                Ok(Command::SetNames { names: before })
            }
            Command::SetProbeNames { probe, names } => {
                let found = self
                    .probes
                    .iter_mut()
                    .find(|each| each.id == *probe)
                    .ok_or(format!("there is no probe `{probe}`"))?;
                let before = std::mem::replace(&mut found.names, names.clone());
                Ok(Command::SetProbeNames {
                    probe: probe.clone(),
                    names: before,
                })
            }
            Command::SetModuleName { name } => {
                let before = std::mem::replace(&mut self.name, name.clone());
                Ok(Command::SetModuleName { name: before })
            }
            Command::Become { module } => {
                let mut next = (**module).clone();
                next.normalize();
                let before = std::mem::replace(self, next);
                Ok(Command::Become {
                    module: Box::new(before),
                })
            }
            Command::SetOf { instance, of } => {
                let found = instance_mut(self, instance)?;
                let before = std::mem::replace(&mut found.of, of.clone());
                Ok(Command::SetOf {
                    instance: instance.clone(),
                    of: before,
                })
            }
        }
    }
}

/// A module being edited, with what has been done to it.
#[derive(Clone, Debug)]
pub struct Document {
    module: Module,
    /// For each group applied, the commands that undo it, in the order to
    /// apply them.
    done: Vec<Vec<Command>>,
    /// For each group undone, the commands that redo it.
    undone: Vec<Vec<Command>>,
}

impl Document {
    /// Starts editing a module. It must be sound, as every later state
    /// will be.
    pub fn new(mut module: Module, symbols: &dyn Symbols) -> Result<Document, String> {
        module.normalize();
        match unsound(&module, symbols) {
            Some(problem) => Err(problem),
            None => Ok(Document {
                module,
                done: Vec::new(),
                undone: Vec::new(),
            }),
        }
    }

    /// Starts editing a module that need only be well formed. Where its
    /// drawing disagrees with its netlist, as a file changed by hand or
    /// a module whose parts have changed may, it can still be opened and
    /// put right; [`Document::apply`] then refuses only what would add
    /// to what is wrong.
    pub fn open(mut module: Module) -> Result<Document, String> {
        module.normalize();
        match module.problems().into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(Document {
                module,
                done: Vec::new(),
                undone: Vec::new(),
            }),
        }
    }

    pub fn module(&self) -> &Module {
        &self.module
    }

    /// How many steps have been made and not taken back.
    pub fn steps(&self) -> usize {
        self.done.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// Applies a group of commands as one step. If any cannot be applied,
    /// or the result has something wrong with it that was not wrong
    /// before, nothing changes and the reason is returned. A module that
    /// starts sound therefore stays sound.
    pub fn apply(&mut self, group: &[Command], symbols: &dyn Symbols) -> Result<(), String> {
        let mut inverse = self.run(group)?;
        let after = faults(&self.module, symbols);
        if !after.is_empty() {
            // Seldom reached, so what was wrong before is worked out
            // only here, by going back to look.
            self.run(&inverse).expect("undoing what was just done");
            let before = faults(&self.module, symbols);
            if let Some(new) = after.into_iter().find(|fault| !before.contains(fault)) {
                return Err(new);
            }
            inverse = self.run(group).expect("doing again what was just done");
        }
        if !group.is_empty() {
            self.done.push(inverse);
            self.undone.clear();
        }
        Ok(())
    }

    /// Applies commands in order and returns the commands that undo them,
    /// in the order to apply those. On an error, undoes what it did.
    fn run(&mut self, group: &[Command]) -> Result<Vec<Command>, String> {
        let mut inverse = Vec::with_capacity(group.len());
        for command in group {
            match self.module.apply(command) {
                Ok(undo) => inverse.push(undo),
                Err(error) => {
                    for undo in inverse.iter().rev() {
                        self.module.apply(undo).expect("undoing what was just done");
                    }
                    return Err(error);
                }
            }
        }
        inverse.reverse();
        Ok(inverse)
    }

    /// Takes back the last step. Returns false if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(group) = self.done.pop() else {
            return false;
        };
        let redo = self
            .run(&group)
            .expect("a step that was done can be undone");
        self.undone.push(redo);
        true
    }

    /// Does again the last step taken back. Returns false if there is
    /// none.
    pub fn redo(&mut self) -> bool {
        let Some(group) = self.undone.pop() else {
            return false;
        };
        let undo = self
            .run(&group)
            .expect("a step that was undone can be redone");
        self.done.push(undo);
        true
    }
}

/// Everything wrong with a module: in its own form, and between its
/// drawing and its netlist.
fn faults(module: &Module, symbols: &dyn Symbols) -> Vec<String> {
    let mut faults = module.problems();
    faults.extend(disagreements(module, symbols));
    faults
}

/// The first thing wrong with a module, if anything is.
fn unsound(module: &Module, symbols: &dyn Symbols) -> Option<String> {
    faults(module, symbols).into_iter().next()
}
