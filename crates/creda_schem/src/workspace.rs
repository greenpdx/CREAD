//! A project being edited: its modules, each in an editor of its own,
//! and one list of what has been done across all of them.
//!
//! Most steps change one module. Some change several, or make or remove
//! one: renaming a module changes it, every module that holds an
//! instance of it, and the name it is kept under. Such a step is done
//! and taken back as one. Undo goes back through the steps in the order
//! they were made, whichever module each was in, and shows the module
//! it changed.

use std::collections::BTreeMap;

use crate::block;
use crate::draw::Values;
use crate::edit::Command;
use crate::editor::{Editor, RADIXES, radix_name};
use crate::library;
use crate::model::{Id, Module, Probe, Project, Radix, Side};
use crate::symbol::Parts;

/// True if `name` can name a module: letters, digits and `_`, not
/// starting with a digit.
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The modules that may not be placed in `name`, each with why: it is
/// `name`, or it holds `name` somewhere inside it.
fn refused_in(modules: &BTreeMap<&str, &Module>, name: &str) -> BTreeMap<String, String> {
    /// The way from `from` down to `to` through instances, if there is
    /// one.
    fn way(
        modules: &BTreeMap<&str, &Module>,
        from: &str,
        to: &str,
        seen: &mut Vec<String>,
    ) -> Option<Vec<String>> {
        if from == to {
            return Some(vec![from.to_owned()]);
        }
        if seen.iter().any(|each| each == from) {
            return None;
        }
        seen.push(from.to_owned());
        modules.get(from)?.instances.iter().find_map(|instance| {
            let mut rest = way(modules, &instance.of, to, seen)?;
            rest.insert(0, from.to_owned());
            Some(rest)
        })
    }
    let mut refused = BTreeMap::new();
    for other in modules.keys() {
        if let Some(way) = way(modules, other, name, &mut Vec::new()) {
            let why = match way.len() {
                1 => format!("`{name}` cannot hold itself"),
                _ => {
                    let holds: Vec<String> = way.iter().map(|each| format!("`{each}`")).collect();
                    format!(
                        "`{name}` cannot hold `{other}`: {}, which would then hold itself",
                        holds.join(" holds ")
                    )
                }
            };
            refused.insert((*other).to_owned(), why);
        }
    }
    refused
}

/// The parts the module `name` may be drawn from, among these modules:
/// every other, with those that would make a loop marked as refused.
fn parts_among(modules: &BTreeMap<&str, &Module>, name: &str) -> Parts {
    let others = modules.values().filter(|module| module.name != name);
    Parts::with_modules(others.copied()).refusing(refused_in(modules, name))
}

/// One thing done as part of a step, kept as what takes it back. Each
/// but the first is undone by doing it, which leaves what does it again.
enum Change {
    /// One step of this module's own list: undone going back, done
    /// again going forward.
    Edit(String),
    /// A module to put into the project, or with `None` to take out.
    Module(String, Option<Box<Editor>>),
    /// A module to keep under another name.
    Name { from: String, to: String },
    /// The module to make the top.
    Top(String),
}

/// A step: the changes that take it back, or that do it again, in the
/// order to make them.
struct Entry(Vec<Change>);

pub struct Workspace {
    name: String,
    top: String,
    /// Every module, each with its own view.
    editors: BTreeMap<String, Editor>,
    /// The module on screen.
    current: String,
    /// The instance the module on screen is looked at as: the IDs of
    /// the instances from the top down to it, none for the top itself.
    /// `None` when it is looked at as no instance, as a module is that
    /// was opened by its name and is used more than once, or not at
    /// all.
    view: Option<Vec<Id>>,
    size: (f64, f64),
    seed: u64,
    /// Goes up when modules come and go, as an editor's does for edits.
    revision: u64,
    /// The revisions of editors gone or put aside, so that the whole
    /// only ever goes up.
    retired: u64,
    done: Vec<Entry>,
    undone: Vec<Entry>,
    /// How many steps each editor had when last looked at.
    counts: BTreeMap<String, usize>,
    /// What the last undo or redo did, or why something was refused,
    /// when that is not in the module on screen.
    message: Option<String>,
    /// The modules that come with the tool, which can be placed as the
    /// project's own: placing one copies it into the project, with any
    /// it holds, unless the project has one of that name already.
    library: BTreeMap<String, Module>,
    /// What was last copied, from any module, to paste into any.
    clip: Option<crate::editor::Clip>,
}

impl Workspace {
    /// Starts editing a project. Each module need only be well formed.
    pub fn open(
        project: &Project,
        width: f64,
        height: f64,
        seed: u64,
    ) -> Result<Workspace, String> {
        Workspace::open_with(project, None, width, height, seed)
    }

    /// The same, with the modules that come with the tool, from the
    /// library project: its modules but its top, which places every one
    /// to check them and is not one to place.
    pub fn open_with(
        project: &Project,
        library: Option<&Project>,
        width: f64,
        height: f64,
        seed: u64,
    ) -> Result<Workspace, String> {
        let library: BTreeMap<String, Module> = library
            .iter()
            .flat_map(|library| {
                let modules = library.modules.iter();
                modules.filter(move |(name, _)| **name != library.top)
            })
            .map(|(name, module)| (name.clone(), module.clone()))
            .collect();
        let mut opened = Workspace {
            name: project.name.clone(),
            current: project.top.clone(),
            top: project.top.clone(),
            editors: BTreeMap::new(),
            view: Some(Vec::new()),
            size: (width, height),
            seed,
            revision: 0,
            retired: 0,
            done: Vec::new(),
            undone: Vec::new(),
            counts: BTreeMap::new(),
            message: None,
            clip: None,
            library: library.clone(),
        };
        let mut modules: BTreeMap<&str, &Module> = project
            .modules
            .iter()
            .map(|(name, module)| (name.as_str(), module))
            .collect();
        for (name, module) in &library {
            modules.entry(name.as_str()).or_insert(module);
        }
        for (name, module) in &project.modules {
            let seed = opened.next_seed();
            let parts = parts_among(&modules, name);
            let editor = Editor::open(module.clone(), parts, width, height, seed)
                .map_err(|error| format!("modules/{name}.ron: {error}"))?;
            opened.editors.insert(name.clone(), editor);
        }
        if !opened.editors.contains_key(&opened.top) {
            return Err(format!("there is no module `{}`", opened.top));
        }
        opened.settle();
        Ok(opened)
    }

    /// A new project of one empty module, `main`.
    pub fn blank(name: &str, width: f64, height: f64, seed: u64) -> Result<Workspace, String> {
        Workspace::blank_with(name, None, width, height, seed)
    }

    /// The same, with the modules that come with the tool.
    pub fn blank_with(
        name: &str,
        library: Option<&Project>,
        width: f64,
        height: f64,
        seed: u64,
    ) -> Result<Workspace, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a project needs a name".into());
        }
        let main = Module {
            name: "main".to_owned(),
            ..Module::default()
        };
        let project = Project {
            name: name.to_owned(),
            top: "main".to_owned(),
            modules: BTreeMap::from([("main".to_owned(), main)]),
        };
        Workspace::open_with(&project, library, width, height, seed)
    }

    fn next_seed(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.seed
    }

    // ---- what there is ----

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Renames the project. Its modules keep their names.
    pub fn set_name(&mut self, name: &str) {
        let name = name.trim();
        if !name.is_empty() && name != self.name {
            self.name = name.to_owned();
            self.revision += 1;
        }
    }

    pub fn top(&self) -> &str {
        &self.top
    }

    /// The name of the module on screen.
    pub fn current(&self) -> &str {
        &self.current
    }

    /// The names of the modules, in order.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        self.editors.keys().map(String::as_str)
    }

    pub fn module(&self, name: &str) -> Option<&Module> {
        self.editors.get(name).map(Editor::module)
    }

    /// The project as it is now.
    pub fn project(&self) -> Project {
        Project {
            name: self.name.clone(),
            top: self.top.clone(),
            modules: self
                .editors
                .iter()
                .map(|(name, editor)| (name.clone(), editor.module().clone()))
                .collect(),
        }
    }

    /// A number that goes up whenever the project may have changed.
    pub fn revision(&self) -> u64 {
        let edits: u64 = self.editors.values().map(Editor::revision).sum();
        edits + self.revision + self.retired
    }

    /// What the last undo or redo did, or why the last thing asked of
    /// the project was refused, if there is anything to say.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Leaves something to be said about the project, such as why what
    /// was asked of it was refused.
    pub fn say(&mut self, message: String) {
        self.message = Some(message);
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    // ---- the editors ----

    /// The editor of the module on screen.
    pub fn editor(&self) -> &Editor {
        &self.editors[&self.current]
    }

    pub fn editor_of(&self, name: &str) -> Option<&Editor> {
        self.editors.get(name)
    }

    /// Does something with the editor of the module on screen. A step
    /// it makes there joins the project's list.
    pub fn edit<T>(&mut self, act: impl FnOnce(&mut Editor) -> T) -> T {
        let name = self.current.clone();
        self.edit_in(&name, act)
            .expect("the module on screen is one of the modules")
    }

    /// The same with the editor of any module, if there is such a one.
    pub fn edit_in<T>(&mut self, name: &str, act: impl FnOnce(&mut Editor) -> T) -> Option<T> {
        let editor = self.editors.get_mut(name)?;
        let before = editor.steps();
        let result = act(editor);
        // What the project last said stays until something is done: a
        // pointer moving over the sheet does not take it away.
        if editor.steps() != before {
            self.message = None;
        }
        self.note(name);
        self.copy_from_library(name);
        Some(result)
    }

    /// Takes into the project's list the steps an editor has made since
    /// it was last looked at.
    fn note(&mut self, name: &str) {
        let steps = self.editors[name].steps();
        let before = self.counts.get(name).copied().unwrap_or(0);
        for _ in before..steps {
            self.done.push(Entry(vec![Change::Edit(name.to_owned())]));
            self.undone.clear();
        }
        self.counts.insert(name.to_owned(), steps);
        if steps > before {
            self.prune();
        }
        if steps != before {
            // The module may look different from outside now: every
            // sheet that holds it is drawn from it as it is.
            self.refresh_parts();
        }
    }

    /// A key: undo and redo are the project's, and anything else goes
    /// to the editor of the module on screen. Returns whether it meant
    /// anything.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        match (key, ctrl) {
            ("z" | "Z", true) if !shift => {
                self.undo();
                true
            }
            ("z" | "Z" | "y", true) => {
                self.redo();
                true
            }
            // Into the one instance that is selected, if it is of a
            // module; and up one.
            ("Enter", false) if !self.editor().wiring() => {
                // With an instance selected the key is answered, by
                // going in or by saying why not.
                match self.editor().selected_instance().cloned() {
                    Some(instance) => {
                        self.enter_or_say(&instance);
                        true
                    }
                    None => false,
                }
            }
            // Copy, paste and duplicate. What is copied stays to be
            // pasted into any module.
            ("c" | "C", true) if !shift => match self.edit(Editor::copy) {
                Some(clip) => {
                    self.message = Some(match clip.len() {
                        1 => "copied 1 thing".to_owned(),
                        many => format!("copied {many} things"),
                    });
                    self.clip = Some(clip);
                    true
                }
                None => true,
            },
            // Cut: copied, and then deleted, in one step to undo.
            ("x" | "X", true) if !shift => match self.edit(Editor::cut) {
                Some(clip) => {
                    self.message = Some(match clip.len() {
                        1 => "cut 1 thing".to_owned(),
                        many => format!("cut {many} things"),
                    });
                    self.clip = Some(clip);
                    true
                }
                None => true,
            },
            ("v" | "V", true) if !shift => {
                match self.clip.clone() {
                    Some(clip) => self.edit(|editor| editor.paste(&clip, true)),
                    None => {
                        self.message = Some("nothing has been copied".to_owned());
                        false
                    }
                };
                true
            }
            ("d" | "D", true) if !shift => {
                self.edit(Editor::duplicate);
                true
            }
            ("u" | "U", false) if !self.editor().wiring() => self.leave(),
            // Inside an instance a probe is the top module's, on this
            // instance's signal; at the top it is the editor's own key.
            ("p" | "P", false) if self.view.as_ref().is_some_and(|path| !path.is_empty()) => {
                match self.editor().selected_signal() {
                    Some(signal) => {
                        let on = self.probe_here(&signal).is_some();
                        let radix = self.editor().first_radix(&signal);
                        self.set_probe(&signal, if on { "none" } else { radix })
                    }
                    None => {
                        self.message = Some("select a wire or a port to probe".to_owned());
                        false
                    }
                }
            }
            _ => self.edit(|editor| editor.key(key, ctrl, shift)),
        }
    }

    /// Goes into an instance, or leaves why not to be read.
    fn enter_or_say(&mut self, instance: &str) -> bool {
        match self.enter(instance) {
            Ok(()) => true,
            Err(why) => {
                self.message = Some(why);
                false
            }
        }
    }

    /// A double click at a point of the screen: on an instance of a
    /// module it goes in. Returns false if it was on anything else,
    /// which is then the editor's to deal with.
    pub fn double_click(&mut self, x: f64, y: f64) -> bool {
        let Some(instance) = self.editor().instance_at(x, y) else {
            return false;
        };
        let module = self.editor().module();
        let of = module.instances.iter().find(|each| each.id == instance);
        let drawn = |of: &str| self.editors.contains_key(of) && !self.is_verilog(of);
        match of.is_some_and(|instance| drawn(&instance.of)) {
            true => self.enter_or_say(&instance),
            false => false,
        }
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        self.size = (width, height);
        self.edit(|editor| editor.resize(width, height));
    }

    /// Gives the module on screen what its ports and nets carry, to
    /// draw on its wires, if it is looked at as an instance; and takes
    /// values away from every other module, and from this one with
    /// `None`.
    pub fn show_values(&mut self, values: Option<Values>) {
        let shown = match self.view {
            Some(_) => values,
            None => None,
        };
        for (name, editor) in &mut self.editors {
            if *name != self.current && editor.values().is_some() {
                editor.set_values(None);
            }
        }
        let editor = self.editors.get_mut(&self.current);
        editor.expect("the module on screen").set_values(shown);
    }

    // ---- probes ----

    /// The rows of the waveform: the probes of the top module, in
    /// order. For each its ID, the key of its signal, the name of that
    /// by the way to it, and how its value is written. The name of one
    /// whose signal is no longer there says so.
    pub fn rows(&self) -> Vec<(Id, String, String, Radix)> {
        let project = self.project();
        let probes = &self.editors[&self.top].module().probes;
        probes
            .iter()
            .map(|probe| {
                let name = project.signal_name(&probe.via, &probe.of);
                let name = name.unwrap_or_else(|| format!("{} (gone)", probe.key()));
                (probe.id.clone(), probe.key(), name, probe.radix)
            })
            .collect()
    }

    /// The probe on a port or net of the module on screen, as the
    /// instance it is looked at as, if it has one.
    pub fn probe_here(&self, signal: &str) -> Option<&Probe> {
        let path = self.view.as_ref()?;
        let probes = &self.editors[&self.top].module().probes;
        probes
            .iter()
            .find(|probe| probe.of == signal && probe.via == *path)
    }

    /// Puts a probe on a port or net of the module on screen, as the
    /// instance it is looked at as, takes it off with `none`, or sets
    /// how its value is written: `hex`, `binary`, `decimal` or
    /// `signed`. The probe is the top module's. Returns false, with
    /// why to be read, if it was refused.
    pub fn set_probe(&mut self, signal: &str, radix: &str) -> bool {
        let Some(path) = self.view.clone() else {
            self.message = Some(format!(
                "`{}` is shown as no one instance of it: go in through an instance to probe what is inside",
                self.current
            ));
            return false;
        };
        if path.is_empty() {
            // At the top it is the module's own, as it always was.
            return self.edit(|editor| editor.set(signal, "probe", radix));
        }
        let Some((_, radix)) = RADIXES.iter().find(|(name, _)| *name == radix) else {
            self.message = Some(format!("`{radix}` is not a way to write a probe's value"));
            return false;
        };
        let top = self.top.clone();
        let existing = self.probe_here(signal).map(|probe| probe.id.clone());
        let done = self.edit_in(&top, |editor| {
            let command = match (existing, radix) {
                (None, None) => return true,
                (Some(id), None) => Command::RemoveProbe { id },
                (Some(probe), Some(radix)) => Command::SetRadix {
                    probe,
                    radix: *radix,
                },
                (None, Some(radix)) => Command::AddProbe {
                    index: editor.module().probes.len(),
                    probe: Probe {
                        id: editor.fresh('b'),
                        of: signal.to_owned(),
                        radix: *radix,
                        via: path,
                        names: None,
                    },
                },
            };
            editor.run(&[command])
        });
        done.unwrap_or(false)
    }

    /// The top module's probes made what a testbench's `$dumpvars` named,
    /// in place of those it had, as one step to undo: each a number of
    /// levels (0 for every one) from a place, by the names of the
    /// instances on the way to it from the top (empty for the top), or a
    /// port or net by its way. Every port and then every net of each
    /// drawn module in reach; a Verilog block has none inside to probe.
    /// At most `most`. Gives how many there are and how many were left
    /// out; or why a place is none.
    pub fn probe_dumps(
        &mut self,
        dumps: &[(u32, String)],
        most: usize,
    ) -> Result<(usize, usize), String> {
        let project = self.project();
        let top = self.top.clone();
        let mut found: Vec<(Vec<Id>, Id)> = Vec::new();
        fn every(
            project: &Project,
            module: &Module,
            via: &[Id],
            left: u32,
            found: &mut Vec<(Vec<Id>, Id)>,
        ) {
            for id in module
                .ports
                .iter()
                .map(|port| &port.id)
                .chain(module.nets.iter().map(|net| &net.id))
            {
                let one = (via.to_vec(), id.clone());
                if !found.contains(&one) {
                    found.push(one);
                }
            }
            if left == 1 {
                return;
            }
            for instance in &module.instances {
                if let Some(inner) = project.modules.get(&instance.of) {
                    let mut deeper = via.to_vec();
                    deeper.push(instance.id.clone());
                    every(project, inner, &deeper, left.saturating_sub(1), found);
                }
            }
        }
        for (levels, from) in dumps {
            let mut module = &project.modules[&top];
            let mut via: Vec<Id> = Vec::new();
            let steps: Vec<&str> = from.split('.').filter(|step| !step.is_empty()).collect();
            let mut signal = None;
            for (at, step) in steps.iter().enumerate() {
                if let Some(instance) = module.instances.iter().find(|each| each.name == *step) {
                    match project.modules.get(&instance.of) {
                        Some(inner) => {
                            via.push(instance.id.clone());
                            module = inner;
                            continue;
                        }
                        None => {
                            return Err(format!(
                                "`{from}` is inside `{}`, which is Verilog, not a drawing: nothing in it can be probed",
                                instance.name
                            ));
                        }
                    }
                }
                let named = module
                    .ports
                    .iter()
                    .map(|port| (&port.name, &port.id))
                    .chain(module.nets.iter().map(|net| (&net.name, &net.id)))
                    .find(|(name, _)| *name == step);
                match named {
                    Some((_, id)) if at + 1 == steps.len() => signal = Some(id.clone()),
                    _ => return Err(format!("the design has no `{from}` to probe")),
                }
            }
            match signal {
                Some(id) => {
                    let one = (via, id);
                    if !found.contains(&one) {
                        found.push(one);
                    }
                }
                None => every(&project, module, &via, *levels, &mut found),
            }
        }
        let left_out = found.len().saturating_sub(most);
        found.truncate(most);
        let count = found.len();
        let done = self.edit_in(&top, |editor| {
            let mut group: Vec<Command> = editor
                .module()
                .probes
                .iter()
                .map(|probe| Command::RemoveProbe {
                    id: probe.id.clone(),
                })
                .collect();
            let mut ids: Vec<Id> = Vec::new();
            for (index, (via, of)) in found.into_iter().enumerate() {
                let id = loop {
                    let id = editor.fresh('b');
                    if !ids.contains(&id) {
                        break id;
                    }
                };
                ids.push(id.clone());
                group.push(Command::AddProbe {
                    index,
                    probe: Probe {
                        id,
                        of,
                        radix: Radix::default(),
                        via,
                        names: None,
                    },
                });
            }
            group.is_empty() || editor.run(&group)
        });
        match done {
            Some(true) => Ok((count, left_out)),
            _ => Err(self
                .message
                .clone()
                .unwrap_or_else(|| "the probes could not be set".into())),
        }
    }

    /// How the probe on a port or net here writes its value, by name,
    /// or `none`: what the properties show for it.
    pub fn probe_field(&self, signal: &str) -> &'static str {
        self.probe_here(signal)
            .map_or("none", |probe| radix_name(probe.radix))
    }

    /// Shows the signal of a row of the waveform, by its key: goes to
    /// the instance it is in, and selects every wire of it there.
    pub fn select_row(&mut self, key: &str) -> Result<(), String> {
        let (path, id) = match key.rsplit_once('/') {
            Some((path, id)) => (path.split('/').map(str::to_owned).collect(), id),
            None => (Vec::new(), key),
        };
        if self.view.as_ref() != Some(&path) {
            self.go(&path)?;
        }
        self.edit(|editor| editor.select_signal(id));
        Ok(())
    }

    /// The probe on the port or net that is selected on the sheet, if
    /// it has one: the row to mark.
    pub fn selected_row(&self) -> Option<Id> {
        let signal = self.editor().selected_signal()?;
        self.probe_here(&signal).map(|probe| probe.id.clone())
    }

    /// Takes away the probes of the top module that are on what is no
    /// longer there: inside an instance that has gone, or on a port or
    /// net that has. It is part of the step that made them so, and is
    /// taken back with it.
    fn prune(&mut self) {
        // Seldom anything to look for, and looking takes the whole
        // project: only where a probe is inside an instance.
        let probes = &self.editors[&self.top].module().probes;
        if probes.iter().all(Probe::is_own) {
            return;
        }
        let project = self.project();
        let top = self.top.clone();
        let Some(module) = project.modules.get(&top) else {
            return;
        };
        let gone = |probe: &&Probe| {
            !probe.is_own() && project.signal_name(&probe.via, &probe.of).is_none()
        };
        let group: Vec<Command> = module
            .probes
            .iter()
            .filter(gone)
            .map(|probe| Command::RemoveProbe {
                id: probe.id.clone(),
            })
            .collect();
        if group.is_empty() {
            return;
        }
        let editor = self.editors.get_mut(&top).expect("the top");
        if editor.run(&group) {
            self.counts.insert(top.clone(), editor.steps());
            // Undone first, so that the probes are back before what
            // they are on is looked for again.
            if let Some(Entry(changes)) = self.done.last_mut() {
                changes.insert(0, Change::Edit(top));
            }
        }
    }

    // ---- parts ----

    /// The parts a module may be drawn from: every module as it is now,
    /// with those that would make a loop marked as refused.
    fn parts_for(&self, name: &str) -> Parts {
        let mut modules: BTreeMap<&str, &Module> = self
            .editors
            .iter()
            .map(|(name, editor)| (name.as_str(), editor.module()))
            .collect();
        // The library's, where the project has none of the name: they
        // can be placed, and are copied in when they are.
        for (other, module) in &self.library {
            modules.entry(other.as_str()).or_insert(module);
        }
        parts_among(&modules, name)
    }

    // ---- the library ----

    /// The library's modules that can be placed from it, with what each
    /// says of itself: those the project has none of the name of.
    pub fn library_offered(&self) -> Vec<(&str, &str)> {
        let offered = self
            .library
            .iter()
            .filter(|(name, _)| !self.editors.contains_key(*name));
        offered
            .map(|(name, module)| (name.as_str(), module.note.as_str()))
            .collect()
    }

    /// The modules of the library that `name` needs and the project does
    /// not have: those its instances are of, and those they need, in the
    /// order to put them in.
    fn wanted_from_library(&self, name: &str) -> Vec<String> {
        let mut wanted: Vec<String> = Vec::new();
        let mut look = vec![name.to_owned()];
        while let Some(next) = look.pop() {
            let module = match self.editors.get(&next) {
                Some(editor) => editor.module(),
                None => &self.library[&next],
            };
            for instance in &module.instances {
                let of = &instance.of;
                let missing = !self.editors.contains_key(of) && self.library.contains_key(of);
                if missing && !wanted.contains(of) {
                    wanted.push(of.clone());
                    look.push(of.clone());
                }
            }
        }
        wanted
    }

    /// After an edit of `name`: the modules of the library it now places
    /// and the project lacks are copied in, as part of the same step,
    /// and taken out again with it.
    fn copy_from_library(&mut self, name: &str) {
        let wanted = self.wanted_from_library(name);
        if wanted.is_empty() {
            return;
        }
        let mut back = Vec::new();
        for module in &wanted {
            let seed = self.next_seed();
            let copy = self.library[module].clone();
            let Ok(editor) = Editor::open(copy, Parts::library(), self.size.0, self.size.1, seed)
            else {
                continue;
            };
            back.push(self.turn(Change::Module(module.clone(), Some(Box::new(editor))), true));
        }
        if let Some(Entry(changes)) = self.done.last_mut() {
            changes.extend(back);
        }
        self.revision += 1;
        self.refresh_parts_only();
        let named: Vec<String> = wanted.iter().map(|each| format!("`{each}`")).collect();
        self.message = Some(match named.len() {
            1 => format!("{} is copied into the project from the library", named[0]),
            _ => format!(
                "{} are copied into the project from the library",
                named.join(" and ")
            ),
        });
    }

    /// Gives every editor the modules as they are now.
    fn refresh_parts(&mut self) {
        self.refresh_parts_only();
        self.settle();
    }

    fn refresh_parts_only(&mut self) {
        let names: Vec<String> = self.editors.keys().cloned().collect();
        for name in names {
            let parts = self.parts_for(&name);
            self.editors
                .get_mut(&name)
                .expect("one of the names")
                .set_parts(parts);
        }
    }

    // ---- modules ----

    /// Puts a module on screen, drawn from the others as they are now.
    /// It is looked at as the instance it was being looked at as, if it
    /// was; or else as the top, if it is the top; or as its one
    /// instance, if the design has just one; or as none.
    pub fn show(&mut self, name: &str) -> Result<(), String> {
        if !self.editors.contains_key(name) {
            return Err(format!("there is no module `{name}`"));
        }
        if self.is_verilog(name) {
            return Err(format!(
                "`{name}` is a Verilog block: there is no drawing of it to show; place it from the palette"
            ));
        }
        self.refresh_parts_only();
        let size = self.size;
        let before = (
            std::mem::replace(&mut self.current, name.to_owned()),
            self.view.clone(),
        );
        let editor = self.editors.get_mut(name).expect("just seen");
        editor.resize(size.0, size.1);
        self.settle();
        if before != (self.current.clone(), self.view.clone()) {
            // What is on screen is something else now: the values that
            // were being drawn are not its values.
            self.show_values(None);
        }
        Ok(())
    }

    /// True if a module was imported from Verilog, and is not drawn.
    pub fn is_verilog(&self, name: &str) -> bool {
        let module = self.editors.get(name).map(Editor::module);
        module.is_some_and(|module| module.verilog.is_some())
    }

    // ---- in and out ----

    /// The instance the module on screen is looked at as: the IDs of
    /// the instances from the top down to it, none for the top itself.
    /// `None` when it is looked at as no instance.
    pub fn path(&self) -> Option<&[Id]> {
        self.view.as_deref()
    }

    /// The module at the end of a path from the top, with the values
    /// of its parameters there, if the path leads anywhere.
    fn at(&self, path: &[Id]) -> Option<(&str, BTreeMap<String, u64>)> {
        let mut module = self.editors.get(&self.top)?.module();
        let mut values = module.default_params();
        for step in path {
            let instance = module.instances.iter().find(|each| each.id == *step)?;
            let child = self.editors.get(&instance.of)?.module();
            // What the instance gives, worked out where it is, and the
            // child's own defaults for the rest.
            let mut inside = BTreeMap::new();
            for param in &child.params {
                let given = instance.params.get(&param.name);
                let value = match given {
                    Some(given) => given.eval(&values).ok()?,
                    None => param.default.eval(&inside).ok()?,
                };
                inside.insert(param.name.clone(), value);
            }
            (module, values) = (child, inside);
        }
        Some((module.name.as_str(), values))
    }

    /// Every way from the top down to a module: for each, the IDs of
    /// the instances, and their names joined by dots. At most `most`
    /// of them.
    pub fn ways_to(&self, name: &str, most: usize) -> Vec<(Vec<Id>, String)> {
        let mut ways = Vec::new();
        if name == self.top {
            ways.push((Vec::new(), String::new()));
        }
        let mut open = vec![(self.top.as_str(), Vec::new(), String::new(), 0)];
        while let Some((module, path, label, depth)) = open.pop() {
            // A file may hold a loop; nothing sound is this deep.
            if depth > 64 || ways.len() >= most {
                break;
            }
            let Some(module) = self.editors.get(module).map(Editor::module) else {
                continue;
            };
            for instance in module.instances.iter().rev() {
                // What can be gone into: a module that is drawn.
                if !self.editors.contains_key(&instance.of) || self.is_verilog(&instance.of) {
                    continue;
                }
                let mut path: Vec<Id> = path.clone();
                path.push(instance.id.clone());
                let label = match label.is_empty() {
                    true => instance.name.clone(),
                    false => format!("{label}.{}", instance.name),
                };
                open.push((instance.of.as_str(), path, label, depth + 1));
            }
            // What was just pushed is looked at next; note those that
            // are instances of the module asked for.
            for instance in &module.instances {
                if instance.of == name && self.editors.contains_key(name) {
                    let mut way: Vec<Id> = path.clone();
                    way.push(instance.id.clone());
                    let label = match label.is_empty() {
                        true => instance.name.clone(),
                        false => format!("{label}.{}", instance.name),
                    };
                    ways.push((way, label));
                }
            }
        }
        ways.truncate(most);
        ways
    }

    /// The way to what is on screen, from the top: for each step the
    /// name of the instance, or of the top module for the first, and
    /// the module it is an instance of. Empty when the module on screen
    /// is looked at as no instance.
    pub fn trail(&self) -> Vec<(String, String)> {
        let Some(path) = &self.view else {
            return Vec::new();
        };
        let mut trail = vec![(self.top.clone(), self.top.clone())];
        let mut module = self.editors.get(&self.top).map(Editor::module);
        for step in path {
            let instance =
                module.and_then(|module| module.instances.iter().find(|each| each.id == *step));
            let Some(instance) = instance else {
                break;
            };
            trail.push((instance.name.clone(), instance.of.clone()));
            module = self.editors.get(&instance.of).map(Editor::module);
        }
        trail
    }

    /// Goes into an instance of the module on screen: the module it is
    /// an instance of is shown, as that instance. An instance of a
    /// block of the library has nothing inside to show.
    pub fn enter(&mut self, instance: &str) -> Result<(), String> {
        let module = self.editor().module();
        let found = module.instances.iter().find(|each| each.id == instance);
        let found = found.ok_or_else(|| format!("there is no instance `{instance}` here"))?;
        if self.is_verilog(&found.of) {
            return Err(format!(
                "`{}` is a `{}`, a Verilog block: there is nothing drawn inside it to show",
                found.name, found.of
            ));
        }
        if !self.editors.contains_key(&found.of) {
            return Err(match library::block(&found.of) {
                Some(_) => format!(
                    "`{}` is a `{}`, a block of the library: there is nothing inside it to show",
                    found.name, found.of
                ),
                None => format!("there is no module `{}`", found.of),
            });
        }
        let (of, id) = (found.of.clone(), found.id.clone());
        // Entered from a module looked at as no instance, what is
        // inside is looked at as none either.
        let inside = self.view.clone().map(|mut path| {
            path.push(id);
            path
        });
        self.view = inside;
        self.show(&of)
    }

    /// Whether something has been copied, to be pasted.
    pub fn can_paste(&self) -> bool {
        self.clip.is_some()
    }

    /// Whether the one instance selected can be gone into: it is of a
    /// module that is drawn.
    pub fn enterable(&self) -> bool {
        let editor = self.editor();
        let Some(id) = editor.selected_instance() else {
            return false;
        };
        let module = editor.module();
        let found = module.instances.iter().find(|each| each.id == *id);
        found.is_some_and(|instance| {
            !self.is_verilog(&instance.of) && self.editors.contains_key(&instance.of)
        })
    }

    /// For the one wire or port selected, whether it is probed now, as
    /// P would see it; none with no such thing selected.
    pub fn probed(&self) -> Option<bool> {
        let editor = self.editor();
        let signal = editor.selected_signal()?;
        Some(match self.view.as_ref() {
            Some(path) if !path.is_empty() => self.probe_here(&signal).is_some(),
            _ => editor
                .properties()
                .fields
                .iter()
                .any(|field| field.key == "probe" && field.value != "none"),
        })
    }

    /// Goes up one: the module that holds the instance being looked at
    /// is shown, with that instance selected. Returns false at the top,
    /// or where nothing is looked at as an instance.
    pub fn leave(&mut self) -> bool {
        let Some(mut path) = self.view.clone() else {
            return false;
        };
        let Some(left) = path.pop() else {
            return false;
        };
        if self.go(&path).is_err() {
            return false;
        }
        self.edit(|editor| editor.select(&left));
        true
    }

    /// Shows the module at the end of a path from the top, as the
    /// instance there.
    pub fn go(&mut self, path: &[Id]) -> Result<(), String> {
        let (name, _) = self.at(path).ok_or("there is no such instance")?;
        let name = name.to_owned();
        self.view = Some(path.to_vec());
        self.show(&name)
    }

    /// Holds the view to what there is: after anything that may have
    /// changed the modules, or which is on screen. The module on screen
    /// is given the values of its parameters as it is looked at.
    fn settle(&mut self) {
        let leads_here =
            |path: &Vec<Id>| self.at(path).is_some_and(|(name, _)| name == self.current);
        if !self.view.as_ref().is_some_and(leads_here) {
            let mut ways = self.ways_to(&self.current, 2);
            self.view = match ways.len() {
                1 => ways.pop().map(|(path, _)| path),
                _ => None,
            };
        }
        let context = self
            .view
            .as_ref()
            .and_then(|path| self.at(path))
            .map(|(_, values)| values);
        // What of it the top module has probes on, where it is looked
        // at as an instance below the top: marked as probed.
        let marks: Vec<Id> = match &self.view {
            Some(path) if !path.is_empty() => {
                let probes = &self.editors[&self.top].module().probes;
                let here = probes.iter().filter(|probe| probe.via == *path);
                here.map(|probe| probe.of.clone()).collect()
            }
            _ => Vec::new(),
        };
        let editors = self.editors.iter_mut();
        for (name, editor) in editors {
            // Only what is on screen is looked at as anything.
            let shown = *name == self.current;
            editor.set_context(match shown {
                true => context.clone(),
                false => None,
            });
            editor.set_marks(match shown {
                true => marks.clone(),
                false => Vec::new(),
            });
        }
    }

    /// Why `name` cannot be the name of a new module, if it cannot.
    fn bad_name(&self, name: &str) -> Option<String> {
        if !is_name(name) {
            return Some(format!(
                "`{name}` cannot name a module: letters, digits and `_`, not starting with a digit"
            ));
        }
        if library::block(name).is_some() {
            return Some(format!("`{name}` is a block of the library"));
        }
        self.editors
            .contains_key(name)
            .then(|| format!("there is already a module `{name}`"))
    }

    /// The modules that hold an instance of `name`, in order.
    fn users(&self, name: &str) -> Vec<String> {
        let users = self.editors.iter().filter(|(other, editor)| {
            let instances = &editor.module().instances;
            *other != name && instances.iter().any(|instance| instance.of == name)
        });
        users.map(|(user, _)| user.clone()).collect()
    }

    /// Adds an empty module and puts it on screen.
    pub fn add(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if let Some(why) = self.bad_name(name) {
            return Err(why);
        }
        let module = Module {
            name: name.to_owned(),
            ..Module::default()
        };
        let seed = self.next_seed();
        let editor = Editor::open(module, Parts::library(), self.size.0, self.size.1, seed)?;
        self.step(vec![Change::Module(
            name.to_owned(),
            Some(Box::new(editor)),
        )])?;
        self.show(name)
    }

    /// Brings in a module made of Verilog: a block to place, with no
    /// drawing. One made of Verilog before under that name, replaced.
    pub fn add_verilog(&mut self, module: Module) -> Result<(), String> {
        let name = module.name.clone();
        match self.editors.get(&name) {
            Some(editor) if editor.module().verilog.is_none() => {
                return Err(format!(
                    "the project has a module `{name}` drawn already; give the block another name"
                ));
            }
            Some(_) => {}
            None => {
                if let Some(why) = self.bad_name(&name) {
                    return Err(why);
                }
            }
        }
        let seed = self.next_seed();
        let editor = Editor::open(module, Parts::library(), self.size.0, self.size.1, seed)?;
        self.step(vec![Change::Module(name, Some(Box::new(editor)))])
    }

    /// Puts a Verilog block's pins: every port of it, once each, in the
    /// order given, on the side given. Each keeps its ID, so what is
    /// wired to it stays wired, and where it is placed the wires on its
    /// pins go to where the pins are now. One step; nothing if they are
    /// so already. If the wires cannot all go (one would run into
    /// another), the pins are put all the same and the wires left where
    /// they were, to be drawn again by hand: what says so is returned.
    pub fn arrange_verilog(
        &mut self,
        name: &str,
        pins: &[(String, Side)],
    ) -> Result<Option<String>, String> {
        let module = self
            .module(name)
            .ok_or_else(|| format!("there is no module `{name}`"))?;
        let imported = module.verilog.as_ref().ok_or_else(|| {
            format!("`{name}` is not a Verilog block: its pins are where its ports are put in its drawing")
        })?;
        let mut have: Vec<&str> = module.ports.iter().map(|port| port.name.as_str()).collect();
        let mut given: Vec<&str> = pins.iter().map(|(name, _)| name.as_str()).collect();
        have.sort_unstable();
        given.sort_unstable();
        if have != given {
            return Err(format!(
                "the pins of `{name}` are {}: each of them, once",
                have.join(", ")
            ));
        }
        if pins.iter().any(|(_, side)| *side == Side::Auto) {
            return Err("each pin goes on the left or the right".to_owned());
        }
        let netlist = crate::verilog::arrange(&imported.netlist, pins)?;
        let arranged = crate::verilog::read(name, &imported.source, &netlist)?;
        let same = arranged.ports.len() == module.ports.len()
            && arranged.ports.iter().zip(&module.ports).all(|(new, old)| {
                new.name == old.name && new.side.is_left(new.dir) == old.side.is_left(old.dir)
            });
        if same {
            return Ok(None);
        }
        // Where it is placed, the wires on its pins go to where the pins
        // are now: in the same step.
        let mut changes = Vec::new();
        let mut groups = Vec::new();
        for user in self.users(name) {
            let editor = &self.editors[&user];
            let mut parts = editor.parts().clone();
            parts.add(&arranged);
            let group = editor.follow_parts(&parts);
            if !group.is_empty() {
                changes.push(Change::Edit(user));
                groups.push(group);
            }
        }
        let users: Vec<String> = changes
            .iter()
            .filter_map(|change| match change {
                Change::Edit(user) => Some(user.clone()),
                _ => None,
            })
            .collect();
        let seed = self.next_seed();
        let editor = Editor::open(
            arranged.clone(),
            Parts::library(),
            self.size.0,
            self.size.1,
            seed,
        )?;
        changes.insert(0, Change::Module(name.to_owned(), Some(Box::new(editor))));
        let Err(why) = self.step_with(changes, groups) else {
            return Ok(None);
        };
        // What the editors refused is done otherwise: not theirs to say.
        for user in &users {
            if let Some(editor) = self.editors.get_mut(user) {
                editor.forget_message();
            }
        }
        let seed = self.next_seed();
        let editor = Editor::open(arranged, Parts::library(), self.size.0, self.size.1, seed)?;
        self.step(vec![Change::Module(
            name.to_owned(),
            Some(Box::new(editor)),
        )])?;
        Ok(Some(format!(
            "the pins of `{name}` are put, but not all the wires on them in {} could follow ({why}): draw those again where they are marked",
            users
                .iter()
                .map(|user| format!("`{user}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    /// Removes a module that is not the top and that no other uses.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        if !self.editors.contains_key(name) {
            return Err(format!("there is no module `{name}`"));
        }
        if name == self.top {
            return Err(format!(
                "`{name}` is the top module; make another the top first"
            ));
        }
        if let Some(user) = self.users(name).first() {
            return Err(format!("`{name}` is used in `{user}`"));
        }
        self.step(vec![Change::Module(name.to_owned(), None)])?;
        let next = self.current.clone();
        self.show(&next)
    }

    pub fn make_top(&mut self, name: &str) -> Result<(), String> {
        if !self.editors.contains_key(name) {
            return Err(format!("there is no module `{name}`"));
        }
        if name == self.top {
            return Ok(());
        }
        if self.is_verilog(name) {
            return Err(format!(
                "`{name}` is a Verilog block, and the top is a module that is drawn: place it in one"
            ));
        }
        self.step(vec![Change::Top(name.to_owned())])
    }

    /// Gives a module another name: the module itself, every instance
    /// of it in every other module, and the top if it is the top. One
    /// step, taken back as one.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let to = to.trim();
        if !self.editors.contains_key(from) {
            return Err(format!("there is no module `{from}`"));
        }
        if from == to {
            return Ok(());
        }
        if let Some(why) = self.bad_name(to) {
            return Err(why);
        }
        let users = self.users(from);
        // The name it is kept under first, so that when its instances
        // are turned to the new name there is a module of that name.
        let mut changes = vec![
            Change::Name {
                from: from.to_owned(),
                to: to.to_owned(),
            },
            Change::Edit(to.to_owned()),
        ];
        changes.extend(users.iter().cloned().map(Change::Edit));
        let mut groups = vec![vec![Command::SetModuleName {
            name: to.to_owned(),
        }]];
        for user in &users {
            let instances = &self.editors[user].module().instances;
            let turned = instances.iter().filter(|instance| instance.of == from);
            groups.push(
                turned
                    .map(|instance| Command::SetOf {
                        instance: instance.id.clone(),
                        of: to.to_owned(),
                    })
                    .collect(),
            );
        }
        self.step_with(changes, groups)
    }

    /// Makes a block of the instances selected in the module on screen:
    /// a new module of this name holds them, with a port for each net
    /// that something outside is on too, and an instance of it stands
    /// where they were. The circuit is the same. Probes on what went
    /// inside are led there. One step, taken back as one.
    pub fn make_block(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if let Some(why) = self.bad_name(name) {
            return Err(why);
        }
        let parent = self.current.clone();
        let editor = self.editor();
        let selection: std::collections::BTreeSet<Id> =
            editor.selection().map(str::to_owned).collect();
        let mut seed = self.seed;
        let made = block::make(editor.module(), &selection, name, editor.parts(), &mut seed)?;
        self.seed = seed;

        // The probes of the top that are on what went inside, or go
        // through it.
        let project = self.project();
        let mut top = match self.top == parent {
            true => made.parent.clone(),
            false => project.modules[&self.top].clone(),
        };
        let mut led_any = false;
        for probe in &mut top.probes {
            // The module at each step of the way, as it was.
            let mut way = vec![self.top.as_str()];
            let mut at = project.modules.get(&self.top);
            for step in &probe.via {
                let instance =
                    at.and_then(|module| module.instances.iter().find(|each| each.id == *step));
                at = instance.and_then(|instance| project.modules.get(&instance.of));
                match instance {
                    Some(instance) => way.push(instance.of.as_str()),
                    None => break,
                }
            }
            if way.len() != probe.via.len() + 1 {
                continue;
            }
            let led = block::lead(probe, &way, &parent, &selection, &made);
            led_any |= led != *probe;
            *probe = led;
        }

        let child_seed = self.next_seed();
        let child = Editor::open(
            made.child.clone(),
            Parts::library(),
            self.size.0,
            self.size.1,
            child_seed,
        )?;
        let mut changes = vec![
            Change::Module(name.to_owned(), Some(Box::new(child))),
            Change::Edit(parent.clone()),
        ];
        let mut groups = Vec::new();
        if self.top == parent {
            groups.push(vec![Command::Become {
                module: Box::new(top),
            }]);
        } else {
            groups.push(vec![Command::Become {
                module: Box::new(made.parent.clone()),
            }]);
            if led_any {
                changes.push(Change::Edit(self.top.clone()));
                groups.push(vec![Command::Become {
                    module: Box::new(top),
                }]);
            }
        }
        self.step_with(changes, groups)?;
        self.edit(|editor| editor.select(&made.instance));
        Ok(())
    }

    // ---- steps ----

    /// Makes a step of changes none of which is an edit.
    fn step(&mut self, changes: Vec<Change>) -> Result<(), String> {
        self.step_with(changes, Vec::new())
    }

    /// Makes a step: the changes in order, where each that is an edit
    /// to a module applies the next of `groups` to it. If any is
    /// refused, what was done is taken back, and the reason returned.
    fn step_with(&mut self, changes: Vec<Change>, groups: Vec<Vec<Command>>) -> Result<(), String> {
        let mut groups = groups.into_iter();
        let mut back = Vec::new();
        for change in changes {
            let made = match change {
                Change::Edit(name) => {
                    self.refresh_parts();
                    let group = groups.next().expect("a group for each edit");
                    let editor = self
                        .editors
                        .get_mut(&name)
                        .expect("a module of the project");
                    match editor.run(&group) {
                        true => {
                            self.counts.insert(name.clone(), editor.steps());
                            Ok(Change::Edit(name))
                        }
                        false => Err(editor
                            .message()
                            .unwrap_or("the change was refused")
                            .to_owned()),
                    }
                }
                other => Ok(self.turn(other, true)),
            };
            match made {
                Ok(undo) => back.push(undo),
                Err(why) => {
                    // What an edit just made is the last step of its
                    // module, and undoing takes it off again.
                    for undo in back.into_iter().rev() {
                        self.turn(undo, true);
                    }
                    self.refresh_parts();
                    return Err(why);
                }
            }
        }
        back.reverse();
        self.done.push(Entry(back));
        self.undone.clear();
        self.revision += 1;
        self.refresh_parts();
        Ok(())
    }

    /// Makes one change, going back or forward, and returns the change
    /// that goes the other way.
    fn turn(&mut self, change: Change, back: bool) -> Change {
        match change {
            Change::Edit(name) => {
                let editor = self
                    .editors
                    .get_mut(&name)
                    .expect("a module of the project");
                match back {
                    true => editor.undo(),
                    false => editor.redo(),
                };
                self.counts.insert(name.clone(), editor.steps());
                Change::Edit(name)
            }
            Change::Module(name, Some(editor)) => {
                self.counts.insert(name.clone(), editor.steps());
                // One put in where one was: taken back, that one again.
                match self.editors.insert(name.clone(), *editor) {
                    Some(old) => {
                        self.retired += old.revision() + 1;
                        Change::Module(name, Some(Box::new(old)))
                    }
                    None => Change::Module(name, None),
                }
            }
            Change::Module(name, None) => {
                let editor = self.editors.remove(&name).expect("a module of the project");
                self.retired += editor.revision() + 1;
                self.counts.remove(&name);
                if self.current == name {
                    self.current = self.top.clone();
                }
                Change::Module(name, Some(Box::new(editor)))
            }
            Change::Name { from, to } => {
                let editor = self.editors.remove(&from).expect("a module of the project");
                self.editors.insert(to.clone(), editor);
                if let Some(count) = self.counts.remove(&from) {
                    self.counts.insert(to.clone(), count);
                }
                for held in [&mut self.top, &mut self.current] {
                    if *held == from {
                        *held = to.clone();
                    }
                }
                // Steps made under the old name are not looked at again
                // until this one is taken back, and it has that name
                // again: the lists are gone through in order.
                Change::Name { from: to, to: from }
            }
            Change::Top(name) => Change::Top(std::mem::replace(&mut self.top, name)),
        }
    }

    /// Makes the changes of an entry in order, and returns the entry
    /// that goes the other way. `touched` gets the modules it changed.
    fn play(&mut self, entry: Entry, back: bool, touched: &mut Vec<String>) -> Entry {
        let mut other = Vec::new();
        for change in entry.0 {
            let turned = self.turn(change, back);
            match &turned {
                Change::Edit(name) | Change::Module(name, None) => touched.push(name.clone()),
                Change::Name { from, .. } => touched.push(from.clone()),
                Change::Module(_, Some(_)) | Change::Top(_) => {}
            }
            other.push(turned);
        }
        other.reverse();
        Entry(other)
    }

    /// After an undo or redo: every editor sees the modules as they now
    /// are, and the module that was changed is on screen.
    fn after(&mut self, touched: Vec<String>, what: &str) {
        self.revision += 1;
        self.refresh_parts();
        self.message = None;
        let there = |name: &&String| self.editors.contains_key(*name);
        let changed: Vec<&String> = touched.iter().filter(there).collect();
        if !changed.is_empty() && !changed.contains(&&self.current) {
            let shown = changed[0].clone();
            self.message = Some(format!("{what} in `{shown}`"));
            let _ = self.show(&shown);
        } else if !self.editors.contains_key(&self.current) {
            let top = self.top.clone();
            let _ = self.show(&top);
        }
    }

    /// Takes back the last step, whichever module it was in. Returns
    /// false if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.done.pop() else {
            return false;
        };
        let mut touched = Vec::new();
        let redo = self.play(entry, true, &mut touched);
        self.undone.push(redo);
        self.after(touched, "undone");
        true
    }

    /// Does again the last step taken back. Returns false if there is
    /// none.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.undone.pop() else {
            return false;
        };
        let mut touched = Vec::new();
        let undo = self.play(entry, false, &mut touched);
        self.done.push(undo);
        self.after(touched, "done again");
        true
    }
}
