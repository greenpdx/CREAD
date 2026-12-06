//! A project being edited on screen: what the page holds.
//!
//! The page gives it the text of the project's files, tells it the size
//! of the canvas and what the pointer and keys did, asks it to draw, and
//! asks it for the text of the files to write. Everything about the
//! design is in `creda_schem`; this is the part that knows there are
//! several modules, and files.

use std::collections::BTreeMap;

mod restore;

use creda_core::elab::elaborate;
use creda_schem::Command;
use creda_schem::draw::{Values, dump};
use creda_schem::editor::{Button, Editor, Held, RADIXES, Tool, radix_name};
use creda_schem::file::{
    ProjectFile, format_of, has_comments, read_project_with, write_module, write_project_file,
};
use creda_schem::model::Dir;
use creda_schem::{Workspace, library, lower};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::{canvas, zip};

/// The counter of `tests/projects`, to have something to show.
const SAMPLE: [(&str, &str); 2] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/counter/creda.toml"),
    ),
    (
        "modules/counter.ron",
        include_str!("../../../tests/projects/counter/modules/counter.ron"),
    ),
];

/// The design of `tests/projects/levels`: three levels.
const LEVELS: [(&str, &str); 4] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/levels/creda.toml"),
    ),
    (
        "modules/acc.ron",
        include_str!("../../../tests/projects/levels/modules/acc.ron"),
    ),
    (
        "modules/levels.ron",
        include_str!("../../../tests/projects/levels/modules/levels.ron"),
    ),
    (
        "modules/step.ron",
        include_str!("../../../tests/projects/levels/modules/step.ron"),
    ),
];

/// The design of `tests/projects/vblock`: a module that places a
/// Verilog block twice.
const VBLOCK: [(&str, &str); 4] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/vblock/creda.toml"),
    ),
    (
        "modules/vblock.ron",
        include_str!("../../../tests/projects/vblock/modules/vblock.ron"),
    ),
    (
        "verilog/store.json",
        include_str!("../../../tests/projects/vblock/verilog/store.json"),
    ),
    (
        "verilog/store.v",
        include_str!("../../../tests/projects/vblock/verilog/store.v"),
    ),
];

/// The design of `tests/projects/regfile`: a ram written on the clock
/// and read at two addresses at once, its first words from its file.
/// Two detectors of 1011 as state machines, and a count of what one
/// finds: a schematic with machines in it.
const FSM: [(&str, &str); 4] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/fsm/creda.toml"),
    ),
    (
        "modules/fsm.ron",
        include_str!("../../../tests/projects/fsm/modules/fsm.ron"),
    ),
    (
        "modules/detector_s.ron",
        include_str!("../../../tests/projects/fsm/modules/detector_s.ron"),
    ),
    (
        "modules/detector_a.ron",
        include_str!("../../../tests/projects/fsm/modules/detector_a.ron"),
    ),
];

/// What the page opens with: a 4-bit ALU whose operation a 4-bit counter
/// chooses, so that two values go through every operation in turn; the
/// values typed, counted through every case, or random from an LFSR.
const ALU_DEMO: [(&str, &str); 4] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/alu_demo/creda.toml"),
    ),
    (
        "modules/alu_demo.ron",
        include_str!("../../../tests/projects/alu_demo/modules/alu_demo.ron"),
    ),
    (
        "modules/counter.ron",
        include_str!("../../../tests/projects/alu_demo/modules/counter.ron"),
    ),
    (
        "modules/lfsr.ron",
        include_str!("../../../tests/projects/alu_demo/modules/lfsr.ron"),
    ),
];

const REGFILE: [(&str, &str); 3] = [
    (
        "creda.toml",
        include_str!("../../../tests/projects/regfile/creda.toml"),
    ),
    (
        "modules/regfile.ron",
        include_str!("../../../tests/projects/regfile/modules/regfile.ron"),
    ),
    (
        "memory/regfile.mem.hex",
        include_str!("../../../tests/projects/regfile/memory/regfile.mem.hex"),
    ),
];

/// The library project, `library/`: the modules that come with the
/// tool, placed from the palette as a project's own.
const LIBRARY: [(&str, &str); 41] = [
    ("creda.toml", include_str!("../../../library/creda.toml")),
    (
        "modules/bcd_counter.ron",
        include_str!("../../../library/modules/bcd_counter.ron"),
    ),
    (
        "modules/clock_divider.ron",
        include_str!("../../../library/modules/clock_divider.ron"),
    ),
    (
        "modules/counter.ron",
        include_str!("../../../library/modules/counter.ron"),
    ),
    (
        "modules/counter_mod.ron",
        include_str!("../../../library/modules/counter_mod.ron"),
    ),
    (
        "modules/counter_updown.ron",
        include_str!("../../../library/modules/counter_updown.ron"),
    ),
    (
        "modules/debounce.ron",
        include_str!("../../../library/modules/debounce.ron"),
    ),
    (
        "modules/edge_detect.ron",
        include_str!("../../../library/modules/edge_detect.ron"),
    ),
    (
        "modules/everything.ron",
        include_str!("../../../library/modules/everything.ron"),
    ),
    (
        "modules/full_adder.ron",
        include_str!("../../../library/modules/full_adder.ron"),
    ),
    (
        "modules/jk_ff.ron",
        include_str!("../../../library/modules/jk_ff.ron"),
    ),
    (
        "modules/register_file.ron",
        include_str!("../../../library/modules/register_file.ron"),
    ),
    (
        "modules/seven_segment.ron",
        include_str!("../../../library/modules/seven_segment.ron"),
    ),
    (
        "modules/shift_register.ron",
        include_str!("../../../library/modules/shift_register.ron"),
    ),
    (
        "modules/sr_ff.ron",
        include_str!("../../../library/modules/sr_ff.ron"),
    ),
    (
        "modules/sync.ron",
        include_str!("../../../library/modules/sync.ron"),
    ),
    (
        "modules/t_ff.ron",
        include_str!("../../../library/modules/t_ff.ron"),
    ),
    (
        "modules/can_controller.ron",
        include_str!("../../../library/modules/can_controller.ron"),
    ),
    (
        "modules/can_crc.ron",
        include_str!("../../../library/modules/can_crc.ron"),
    ),
    (
        "modules/can_frame_control.ron",
        include_str!("../../../library/modules/can_frame_control.ron"),
    ),
    (
        "modules/can_stuff.ron",
        include_str!("../../../library/modules/can_stuff.ron"),
    ),
    (
        "modules/can_timing.ron",
        include_str!("../../../library/modules/can_timing.ron"),
    ),
    (
        "modules/can_timing_control.ron",
        include_str!("../../../library/modules/can_timing_control.ron"),
    ),
    (
        "modules/detect_1011.ron",
        include_str!("../../../library/modules/detect_1011.ron"),
    ),
    (
        "modules/eth_rx.ron",
        include_str!("../../../library/modules/eth_rx.ron"),
    ),
    (
        "modules/i2c_master.ron",
        include_str!("../../../library/modules/i2c_master.ron"),
    ),
    (
        "modules/i2c_master_control.ron",
        include_str!("../../../library/modules/i2c_master_control.ron"),
    ),
    (
        "modules/i2c_slave.ron",
        include_str!("../../../library/modules/i2c_slave.ron"),
    ),
    (
        "modules/i2c_slave_control.ron",
        include_str!("../../../library/modules/i2c_slave_control.ron"),
    ),
    (
        "modules/multicycle_control.ron",
        include_str!("../../../library/modules/multicycle_control.ron"),
    ),
    (
        "modules/skid_buffer.ron",
        include_str!("../../../library/modules/skid_buffer.ron"),
    ),
    (
        "modules/spi_master_control.ron",
        include_str!("../../../library/modules/spi_master_control.ron"),
    ),
    (
        "modules/spi_master.ron",
        include_str!("../../../library/modules/spi_master.ron"),
    ),
    (
        "modules/spi_slave.ron",
        include_str!("../../../library/modules/spi_slave.ron"),
    ),
    (
        "modules/spi_slave_control.ron",
        include_str!("../../../library/modules/spi_slave_control.ron"),
    ),
    (
        "modules/traffic_light.ron",
        include_str!("../../../library/modules/traffic_light.ron"),
    ),
    (
        "modules/uart_rx.ron",
        include_str!("../../../library/modules/uart_rx.ron"),
    ),
    (
        "modules/uart_rx_control.ron",
        include_str!("../../../library/modules/uart_rx_control.ron"),
    ),
    (
        "modules/uart_tx.ron",
        include_str!("../../../library/modules/uart_tx.ron"),
    ),
    (
        "modules/uart_tx_control.ron",
        include_str!("../../../library/modules/uart_tx_control.ron"),
    ),
    (
        "memory/seven_segment.digits.hex",
        include_str!("../../../library/memory/seven_segment.digits.hex"),
    ),
];

/// The library's modules, read once.
fn library_project() -> &'static creda_schem::Project {
    static READ: std::sync::OnceLock<creda_schem::Project> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        let files: Vec<(String, String)> = LIBRARY
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        read_files(&files).expect("the library reads").0
    })
}

/// The key of the field that makes a block of what is selected.
const MAKE_BLOCK: &str = "make-block";

/// The key of the field of a module's properties that is its name.
const MODULE_NAME: &str = "module-name";

/// Reads a project from its files, each a path and its text. Gives the
/// project, the text of `creda.toml`, the module files by name, and the
/// files of its Verilog blocks by their paths.
#[allow(clippy::type_complexity)]
pub fn read_files(
    files: &[(String, String)],
) -> Result<
    (
        creda_schem::Project,
        String,
        Vec<(String, String)>,
        Vec<(String, String)>,
    ),
    String,
> {
    let depth = |path: &str| path.matches('/').count();
    let project_file = files
        .iter()
        .filter(|(path, _)| path == "creda.toml" || path.ends_with("/creda.toml"))
        .min_by_key(|(path, _)| depth(path))
        .ok_or("there is no `creda.toml`, so this is not a project")?;
    let root = project_file.0.strip_suffix("creda.toml").expect("found so");
    let modules: Vec<(String, String)> = files
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix(root)?.strip_prefix("modules/")?;
            (name.ends_with(".ron") && !name.contains('/')).then(|| (name.to_owned(), text.clone()))
        })
        .collect();
    // Verilog blocks: a netlist each, with the Verilog beside it.
    let in_verilog = |path: &str| -> Option<String> {
        let name = path.strip_prefix(root)?.strip_prefix("verilog/")?;
        (!name.contains('/')).then(|| name.to_owned())
    };
    let kept: Vec<(String, String)> = files
        .iter()
        .filter_map(|(path, text)| Some((in_verilog(path)?, text.clone())))
        .filter(|(name, _)| name.ends_with(".json") || name.ends_with(".v"))
        .collect();
    let blocks: Vec<(String, String, String)> = kept
        .iter()
        .filter_map(|(file, netlist)| {
            let name = file.strip_suffix(".json")?;
            let source = kept.iter().find(|(other, _)| *other == format!("{name}.v"));
            let source = source.map(|(_, text)| text.clone()).unwrap_or_default();
            Some((name.to_owned(), source, netlist.clone()))
        })
        .collect();
    let mut project = read_project_with(&project_file.1, &modules, &blocks)?;
    // The contents of memories, a file each.
    let memories: Vec<(String, String)> = files
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix(root)?.strip_prefix("memory/")?;
            (name.ends_with(".hex") && !name.contains('/')).then(|| (name.to_owned(), text.clone()))
        })
        .collect();
    creda_schem::file::read_memories(&mut project, &memories)?;
    // Testbenches, in Verilog, a file each.
    let benches: Vec<(String, String)> = files
        .iter()
        .filter_map(|(path, text)| {
            let name = path.strip_prefix(root)?.strip_prefix("testbench/")?;
            let verilog = name.ends_with(".v") || name.ends_with(".sv");
            (verilog && !name.contains('/')).then(|| (name.to_owned(), text.clone()))
        })
        .collect();
    let kept = kept
        .into_iter()
        .map(|(file, text)| (format!("verilog/{file}"), text))
        .chain(
            memories
                .into_iter()
                .map(|(file, text)| (format!("memory/{file}"), text)),
        )
        .chain(
            benches
                .into_iter()
                .map(|(file, text)| (format!("testbench/{file}"), text)),
        )
        .collect();
    Ok((project, project_file.1.clone(), modules, kept))
}

/// The most probes a testbench's `$dumpvars` makes: more is more rows
/// than a waveform is read by.
const MOST_DUMPED: usize = 200;

#[wasm_bindgen]
pub struct Project {
    /// The modules, each in its editor, and what has been done to them.
    work: Workspace,
    /// The files as they were last read or written, by path.
    saved: BTreeMap<String, String>,
    /// What the person should know about the files that were opened.
    notes: Vec<String>,
    /// Whether its registers power up as 0 when it is simulated, as its
    /// `creda.toml` may say; else as X.
    power_up_zero: bool,
    /// Its testbenches, in Verilog: each file's name in `testbench/`, and
    /// its text.
    testbenches: BTreeMap<String, String>,
    /// Of the state machine on screen, while simulating: the states and
    /// transitions the run has been through.
    visited: Option<(
        std::collections::BTreeSet<String>,
        std::collections::BTreeSet<String>,
    )>,
}

impl Project {
    /// Opens a project from its files, each a path and its text:
    /// `creda.toml` and the files of `modules/` beside it. They may all
    /// be inside one folder, as in a zip of a project's folder. Other
    /// files are ignored.
    pub fn load(
        files: &[(String, String)],
        width: f64,
        height: f64,
        seed: u64,
    ) -> Result<Project, String> {
        let (project, project_file, modules, verilog) = read_files(files)?;
        let power_up_zero = creda_schem::file::read_project_file(&project_file)
            .is_ok_and(|file| file.power_up.as_deref() == Some("zero"));

        let mut saved = BTreeMap::from([("creda.toml".to_owned(), project_file)]);
        let mut notes = Vec::new();
        for (name, text) in modules {
            if has_comments(&text) {
                notes.push(format!(
                    "modules/{name} has comments, which are not kept when it is saved; a `note` is"
                ));
            }
            saved.insert(format!("modules/{name}"), text);
        }
        let testbenches = verilog
            .iter()
            .filter_map(|(path, text)| {
                Some((path.strip_prefix("testbench/")?.to_owned(), text.clone()))
            })
            .collect();
        saved.extend(verilog);
        for module in project.modules.values() {
            let changed = |imported: &creda_schem::verilog::Imported| imported.stale();
            if module.verilog.as_ref().is_some_and(changed) {
                notes.push(format!(
                    "verilog/{0}.v is not the Verilog that verilog/{0}.json was made from: import it again with `creda import`",
                    module.name
                ));
            }
        }
        let work = Workspace::open_with(&project, Some(library_project()), width, height, seed)?;
        Ok(Project {
            work,
            saved,
            notes,
            power_up_zero,
            testbenches,
            visited: None,
        })
    }

    /// Brings Verilog into the project as a block, made by CReda's own
    /// synthesis, as `creda import --creda` does: `file` the name it was
    /// given, `top` its module if more than one could be, `name` what the
    /// block is called if not that. What it says it made, or why not.
    pub fn import(
        &mut self,
        file: &str,
        source: &str,
        top: Option<&str>,
        name: Option<&str>,
        pins: Option<&[(String, creda_schem::model::Side)]>,
        params: &[(String, String)],
    ) -> Result<String, String> {
        let files = self.files();
        // A file the design reads, among the project's.
        let reader = |want: &str| {
            let base = want.rsplit('/').next().unwrap_or(want);
            files
                .get(want)
                .or_else(|| files.get(&format!("memory/{base}")))
                .cloned()
        };
        let design = creda_synth::synthesize_with(
            &[(file.to_owned(), source.to_owned())],
            top,
            params,
            &reader,
        )
        .map_err(|problems| problems.join("\n"))?;
        let top_name = design.modules[design.top].name.clone();
        let block = name.unwrap_or(&top_name).to_owned();
        // Something the simulator runs, or nothing is kept.
        let netlist = creda_core::elab::elaborate(&design)
            .map_err(|error| format!("`{top_name}`: {error}"))?;
        for cell in &netlist.cells {
            creda_sim::kernel::Kernel::for_cell(&netlist, cell)
                .map_err(|error| format!("cell `{}`: {error}", cell.name))?;
        }
        let written = creda_hdl::yosys_json::write(&design, "CReda");
        let note = format!(
            "{{\n  \"creda\": {{\n    \"source\": \"{}\",\n    \"top\": \"{top_name}\",\n    \"params\": \"{}\"\n  }},",
            creda_schem::verilog::mark(source),
            params
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let mut netlist_text = format!("{note}{}", written.strip_prefix('{').expect("an object"));
        // Its pins where they are asked to be: those it has, in that order;
        // any new after them, where their direction puts them.
        if let Some(pins) = pins {
            use creda_schem::model::Side;
            let fresh = creda_schem::verilog::read(&block, source, &netlist_text)?;
            let mut placed: Vec<(String, Side)> = pins
                .iter()
                .filter(|(name, _)| fresh.ports.iter().any(|port| port.name == *name))
                .cloned()
                .collect();
            for port in &fresh.ports {
                if !placed.iter().any(|(name, _)| *name == port.name) {
                    let side = if port.side.is_left(port.dir) {
                        Side::Left
                    } else {
                        Side::Right
                    };
                    placed.push((port.name.clone(), side));
                }
            }
            netlist_text = creda_schem::verilog::arrange(&netlist_text, &placed)?;
        }
        let module = creda_schem::verilog::read(&block, source, &netlist_text)?;
        self.work.add_verilog(module)?;
        let ports: Vec<String> = design.modules[design.top]
            .ports
            .iter()
            .map(|port| format!("{}[{}]", port.name, port.bits.len()))
            .collect();
        Ok(format!(
            "imported `{top_name}` as the block `{block}`: {} cells, ports {}",
            netlist.cells.len(),
            ports.join(" ")
        ))
    }

    /// See [`Project::set_testbench`].
    pub fn keep_testbench(&mut self, name: &str, text: &str) -> Result<(), String> {
        let fine = (name.ends_with(".v") || name.ends_with(".sv"))
            && !name.contains(['/', '\\'])
            && name.len() > 2
            && !name.starts_with('.');
        if !fine {
            return Err(format!(
                "`{name}` is not a testbench's name: a name ending in .v or .sv"
            ));
        }
        self.testbenches.insert(name.to_owned(), text.to_owned());
        Ok(())
    }

    /// A new project of one empty module.
    pub fn blank(name: &str, width: f64, height: f64, seed: u64) -> Result<Project, String> {
        let work = Workspace::blank_with(name, Some(library_project()), width, height, seed)?;
        let mut project = Project {
            work,
            saved: BTreeMap::new(),
            notes: Vec::new(),
            power_up_zero: false,
            testbenches: BTreeMap::new(),
            visited: None,
        };
        // Nothing has been drawn, so there is nothing yet to lose. The
        // first save to a folder writes every file whatever this says.
        project.saved = project.files();
        Ok(project)
    }

    /// Opens a project from a zip of its files.
    pub fn unzip(bytes: &[u8], width: f64, height: f64, seed: u64) -> Result<Project, String> {
        let files: Vec<(String, String)> = zip::unpack(bytes)?
            .into_iter()
            .filter_map(|(path, bytes)| Some((path, String::from_utf8(bytes).ok()?)))
            .collect();
        Project::load(&files, width, height, seed)
    }

    /// Gives the module on screen values to draw from JSON: the bits of
    /// each port and net by its ID.
    pub fn values_from(&mut self, values: &str) -> Result<(), String> {
        let bits: std::collections::HashMap<String, String> =
            serde_json::from_str(values).map_err(|error| error.to_string())?;
        let visited = self.visited.clone();
        self.show_values(Some(Values { bits, visited }));
        Ok(())
    }

    /// Of the state machine on screen: the states and transitions the
    /// run has been through, from JSON, `null` for not known.
    pub fn visited_from(&mut self, visited: &str) -> Result<(), String> {
        let json: Value = serde_json::from_str(visited).map_err(|error| error.to_string())?;
        let ids = |key: &str| -> std::collections::BTreeSet<String> {
            json[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        };
        self.visited = (!json.is_null()).then(|| (ids("states"), ids("transitions")));
        Ok(())
    }

    /// Applies one command to the top module, as one step.
    fn edit_top(&mut self, command: Command) -> bool {
        let top = self.work.top().to_owned();
        let done = self.work.edit_in(&top, |editor| editor.run(&[command]));
        done.unwrap_or(false)
    }

    /// Gives the module on screen values to draw, if it is looked at as
    /// an instance, or takes them away.
    pub fn show_values(&mut self, values: Option<Values>) {
        self.work.show_values(values);
    }

    /// The port or net that properties with this ID are of: itself, or
    /// for a wire the net it is a wire of.
    fn signal_of(&self, id: &str) -> String {
        let wires = &self.editor().module().geometry.wires;
        let wire = wires.iter().find(|wire| wire.id == id);
        wire.map_or(id, |wire| wire.net.as_str()).to_owned()
    }

    /// The instances of modules below the top, as a tree: for each its
    /// name, the module it is of, its path, whether it is the one being
    /// looked at, and what is inside it.
    fn tree_under(&self, module: &str, path: &[String], depth: usize) -> Vec<Value> {
        let Some(module) = self.work.module(module) else {
            return Vec::new();
        };
        // A file may hold a loop; nothing sound is this deep.
        if depth > 32 {
            return Vec::new();
        }
        // What can be gone into: instances of modules that are drawn.
        let inside = module.instances.iter().filter(|instance| {
            self.work.module(&instance.of).is_some() && !self.work.is_verilog(&instance.of)
        });
        inside
            .map(|instance| {
                let mut path = path.to_vec();
                path.push(instance.id.clone());
                let children = self.tree_under(&instance.of, &path, depth + 1);
                json!({
                    "name": instance.name,
                    "of": instance.of,
                    "current": self.work.path() == Some(&path[..]),
                    "path": path,
                    "children": children,
                })
            })
            .collect()
    }

    pub fn editor(&self) -> &Editor {
        self.work.editor()
    }

    /// The editor of the top module.
    fn top_editor(&self) -> &Editor {
        self.work
            .editor_of(self.work.top())
            .expect("the top is one of the modules")
    }

    /// The modules and what has been done to them.
    pub fn work(&self) -> &Workspace {
        &self.work
    }

    /// Puts a module on screen, drawn from the others as they are now.
    pub fn show(&mut self, name: &str) -> Result<(), String> {
        self.work.show(name)
    }

    /// Adds an empty module and puts it on screen.
    pub fn add(&mut self, name: &str) -> Result<(), String> {
        self.work.add(name)
    }

    /// Removes a module that is not the top and that no other uses.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        self.work.remove(name)
    }

    pub fn make_top(&mut self, name: &str) -> Result<(), String> {
        self.work.make_top(name)
    }

    /// Gives a module another name, in every module that uses it too.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        self.work.rename(from, to)
    }

    /// Every file of the project as it would be written now: its path
    /// from the project's folder, and its text.
    pub fn files(&self) -> BTreeMap<String, String> {
        let project = self.work.project();
        let project_file = ProjectFile {
            name: project.name.clone(),
            top: project.top.clone(),
            // Powering up as zero is format 5's, and what the modules
            // have may need a later one.
            format: match self.power_up_zero {
                true => format_of(project.modules.values()).max(5),
                false => format_of(project.modules.values()),
            },
            power_up: self.power_up_zero.then(|| "zero".to_owned()),
        };
        let mut files =
            BTreeMap::from([("creda.toml".to_owned(), write_project_file(&project_file))]);
        for (name, module) in &project.modules {
            match &module.verilog {
                // A Verilog block is its two files, as they were read.
                Some(imported) => {
                    files.insert(format!("verilog/{name}.json"), imported.netlist.clone());
                    if !imported.source.is_empty() {
                        files.insert(format!("verilog/{name}.v"), imported.source.clone());
                    }
                }
                None => {
                    files.insert(format!("modules/{name}.ron"), write_module(module));
                }
            }
        }
        files.extend(creda_schem::file::memory_files(&project));
        for (name, text) in &self.testbenches {
            files.insert(format!("testbench/{name}"), text.clone());
        }
        files
    }

    /// The paths of the files that differ from what was last read or
    /// written, and of those that are no longer part of the project.
    pub fn unsaved(&self) -> (Vec<String>, Vec<String>) {
        let files = self.files();
        let gone = self.saved.keys().filter(|path| !files.contains_key(*path));
        let gone = gone.cloned().collect();
        let changed = files
            .into_iter()
            .filter(|(path, text)| self.saved.get(path) != Some(text))
            .map(|(path, _)| path)
            .collect();
        (changed, gone)
    }

    /// What is unfinished or wrong: in the module on screen, with where
    /// it is, and in the project as a circuit.
    pub fn problem_list(&self) -> Vec<(String, Option<(i32, i32)>)> {
        let mut list: Vec<(String, Option<(i32, i32)>)> = self
            .editor()
            .problems()
            .into_iter()
            .map(|problem| (problem.text, problem.at))
            .collect();
        let project = self.work.project();
        match lower(&project) {
            Err(error) => list.push((format!("not yet a circuit: {error}"), None)),
            // A circuit, but with something read that nothing drives:
            // allowed, and worth saying.
            Ok(design) => {
                let undriven = elaborate(&design).map_or(0, |netlist| netlist.undriven_bits);
                if undriven > 0 {
                    let bits = if undriven == 1 { "bit is" } else { "bits are" };
                    list.push((
                        format!(
                            "{undriven} {bits} read and driven by nothing; simulated, they are Z"
                        ),
                        None,
                    ));
                }
            }
        }
        list.extend(self.notes.iter().map(|note| (note.clone(), None)));
        list
    }
}

fn refused(result: Result<(), String>) -> Result<(), JsError> {
    result.map_err(|error| JsError::new(&error))
}

#[wasm_bindgen]
impl Project {
    /// Opens a project from its files: the path of each from the
    /// project's folder, and the text of each, in the same order.
    #[wasm_bindgen(constructor)]
    pub fn new(
        paths: Vec<String>,
        texts: Vec<String>,
        width: f64,
        height: f64,
        seed: f64,
    ) -> Result<Project, JsError> {
        let files: Vec<(String, String)> = paths.into_iter().zip(texts).collect();
        Project::load(&files, width, height, seed as u64).map_err(|error| JsError::new(&error))
    }

    /// A project kept with the application, by its name: `counter`, or
    /// `levels`, a design of three levels with two modules each used at
    /// two widths.
    pub fn kept(name: &str, width: f64, height: f64, seed: f64) -> Result<Project, JsError> {
        let files: Vec<(String, String)> = match name {
            "counter" => SAMPLE
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            "levels" => LEVELS
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            "vblock" => VBLOCK
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            "fsm" => FSM
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            "alu_demo" => ALU_DEMO
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            "regfile" => REGFILE
                .map(|(path, text)| (path.to_owned(), text.to_owned()))
                .to_vec(),
            other => {
                return Err(JsError::new(&format!(
                    "there is no project `{other}` kept here"
                )));
            }
        };
        Project::load(&files, width, height, seed as u64).map_err(|error| JsError::new(&error))
    }

    /// The demo the page opens with: the ALU and the counter that
    /// chooses its operation.
    pub fn demo(width: f64, height: f64, seed: f64) -> Project {
        let files = ALU_DEMO.map(|(path, text)| (path.to_owned(), text.to_owned()));
        Project::load(&files, width, height, seed as u64).expect("the demo is a sound project")
    }

    /// The sample counter.
    pub fn sample(width: f64, height: f64, seed: f64) -> Project {
        let files = SAMPLE.map(|(path, text)| (path.to_owned(), text.to_owned()));
        Project::load(&files, width, height, seed as u64).expect("the sample is a sound project")
    }

    /// A project of one module made by rule, `columns` by `rows` gates,
    /// for seeing how the editor does on a large schematic.
    pub fn grid(columns: i32, rows: i32, width: f64, height: f64, seed: f64) -> Project {
        let module = creda_schem::generate::grid("grid", columns.clamp(1, 500), rows.clamp(1, 500));
        let files = [
            (
                "creda.toml".to_owned(),
                "name = \"grid\"\ntop = \"grid\"\nformat = 1\n".to_owned(),
            ),
            ("modules/grid.ron".to_owned(), write_module(&module)),
        ];
        Project::load(&files, width, height, seed as u64).expect("a made grid is a sound project")
    }

    /// A schematic of `columns` by `rows` blocks with registers among
    /// them, made by rule, for seeing how a large one simulates: every
    /// net changes every cycle. To be run powered up as zero.
    pub fn registers(columns: i32, rows: i32, width: f64, height: f64, seed: f64) -> Project {
        let module = creda_schem::generate::registers(
            "registers",
            columns.clamp(2, 500),
            rows.clamp(1, 500),
        );
        let files = [
            (
                "creda.toml".to_owned(),
                "name = \"registers\"\ntop = \"registers\"\nformat = 1\n".to_owned(),
            ),
            ("modules/registers.ron".to_owned(), write_module(&module)),
        ];
        Project::load(&files, width, height, seed as u64)
            .expect("made registers are a sound project")
    }

    /// The same 2,000 blocks in three levels, for seeing how a
    /// hierarchy does: `groups` instances of a module that holds `each`
    /// instances of a hundred blocks with registers.
    pub fn nested(groups: i32, each: i32, width: f64, height: f64, seed: f64) -> Project {
        let modules =
            creda_schem::generate::nested("deep", groups.clamp(1, 50), each.clamp(1, 50), 10, 10);
        let mut files = vec![(
            "creda.toml".to_owned(),
            "name = \"deep\"\ntop = \"deep\"\nformat = 1\n".to_owned(),
        )];
        for module in &modules {
            files.push((format!("modules/{}.ron", module.name), write_module(module)));
        }
        Project::load(&files, width, height, seed as u64)
            .expect("a made hierarchy is a sound project")
    }

    /// A new project of one empty module.
    pub fn empty(name: &str, width: f64, height: f64, seed: f64) -> Result<Project, JsError> {
        Project::blank(name, width, height, seed as u64).map_err(|error| JsError::new(&error))
    }

    /// Opens a project from the bytes of a zip of its files.
    pub fn from_zip(bytes: &[u8], width: f64, height: f64, seed: f64) -> Result<Project, JsError> {
        Project::unzip(bytes, width, height, seed as u64).map_err(|error| JsError::new(&error))
    }

    // ---- files ----

    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.work.name().to_owned()
    }

    /// Renames the project. Its modules keep their names.
    #[wasm_bindgen(setter)]
    pub fn set_name(&mut self, name: &str) {
        self.work.set_name(name);
    }

    /// The paths of every file of the project.
    pub fn all_files(&self) -> Vec<String> {
        self.files().into_keys().collect()
    }

    /// The paths of the files to write to bring the folder up to date.
    pub fn changed_files(&self) -> Vec<String> {
        self.unsaved().0
    }

    /// The paths of the files to remove from the folder.
    pub fn removed_files(&self) -> Vec<String> {
        self.unsaved().1
    }

    /// The text of a file of the project as it would be written now.
    pub fn file(&self, path: &str) -> Option<String> {
        self.files().remove(path)
    }

    /// Tells the project that its files are now written as they are.
    pub fn mark_saved(&mut self) {
        self.saved = self.files();
        self.notes.clear();
    }

    /// Whether the project's registers power up as 0 when it is
    /// simulated, as its `creda.toml` says; else as X.
    pub fn powers_up_zero(&self) -> bool {
        self.power_up_zero
    }

    /// The drawing as Verilog: the top and every module it uses, as a
    /// person would write them.
    pub fn verilog(&self) -> Result<String, JsError> {
        creda_schem::hdl::write(&self.work.project()).map_err(|error| JsError::new(&error))
    }

    /// The names of the project's testbenches, in `testbench/`.
    pub fn testbenches(&self) -> Vec<String> {
        self.testbenches.keys().cloned().collect()
    }

    /// A testbench's text, empty if there is none of that name.
    pub fn testbench(&self, name: &str) -> String {
        self.testbenches.get(name).cloned().unwrap_or_default()
    }

    /// Keeps a testbench with the project, by its file's name: `.v` or
    /// `.sv`, no folders.
    pub fn set_testbench(&mut self, name: &str, text: &str) -> Result<(), JsError> {
        self.keep_testbench(name, text)
            .map_err(|error| JsError::new(&error))
    }

    pub fn remove_testbench(&mut self, name: &str) {
        self.testbenches.remove(name);
    }

    /// A testbench to start from, for the top as it is drawn now.
    pub fn new_testbench(&self) -> Result<String, JsError> {
        creda_live::testbench::template(&self.work.project()).map_err(|error| JsError::new(&error))
    }

    /// What is wrong with a testbench for the top as it is drawn now, as
    /// JSON: `[{line, column, message}]`, empty if it can be played.
    pub fn check_testbench(&self, name: &str, text: &str) -> String {
        let said = creda_live::testbench::check(&self.work.project(), name, text);
        let rows: Vec<Value> = said
            .iter()
            .map(|one| json!({"line": one.line, "column": one.column, "message": one.message}))
            .collect();
        Value::from(rows).to_string()
    }

    /// Verilog in the one layout, its comments kept; refused, with why,
    /// if it does not read or uses macros or `ifdef.
    /// Verilog brought in as a block, without Yosys: `top` and `name`
    /// empty if not given. As JSON: what was made, said, and the block's
    /// name, for the block designer.
    pub fn import_verilog(
        &mut self,
        file: &str,
        source: &str,
        top: &str,
        name: &str,
    ) -> Result<String, JsError> {
        let given = |text: &str| (!text.trim().is_empty()).then(|| text.trim().to_owned());
        let (top, name) = (given(top), given(name));
        let before: Vec<String> = self.work.modules().map(str::to_owned).collect();
        let said = self
            .import(file, source, top.as_deref(), name.as_deref(), None, &[])
            .map_err(|error| JsError::new(&error))?;
        // The block made: the one new, or the one imported again.
        let block = said
            .split("as the block `")
            .nth(1)
            .and_then(|rest| rest.split('`').next())
            .map(str::to_owned)
            .or_else(|| {
                self.work
                    .modules()
                    .find(|name| !before.iter().any(|old| old == name))
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        Ok(json!({"said": said, "block": block}).to_string())
    }

    /// A Verilog block as the block designer shows it, as JSON: its
    /// name, what it was made from, whether its Verilog changed since,
    /// and its pins in the order shown, each with its direction, width
    /// and side.
    pub fn block(&self, name: &str) -> Result<String, JsError> {
        let module = self
            .work
            .module(name)
            .ok_or_else(|| JsError::new(&format!("there is no module `{name}`")))?;
        let imported = module
            .verilog
            .as_ref()
            .ok_or_else(|| JsError::new(&format!("`{name}` is not a Verilog block")))?;
        let pins: Vec<Value> = module
            .ports
            .iter()
            .map(|port| {
                let dir = match port.dir {
                    Dir::In => "in",
                    Dir::Out => "out",
                    Dir::InOut => "inout",
                };
                let side = if port.side.is_left(port.dir) { "left" } else { "right" };
                json!({"name": port.name, "dir": dir, "width": port.width.to_string(), "side": side})
            })
            .collect();
        Ok(
            json!({"name": name, "note": module.note, "stale": imported.stale(), "pins": pins})
                .to_string(),
        )
    }

    /// A Verilog block's Verilog, as it was given.
    pub fn block_source(&self, name: &str) -> Result<String, JsError> {
        let module = self
            .work
            .module(name)
            .ok_or_else(|| JsError::new(&format!("there is no module `{name}`")))?;
        module
            .verilog
            .as_ref()
            .map(|imported| imported.source.clone())
            .ok_or_else(|| JsError::new(&format!("`{name}` is not a Verilog block")))
    }

    /// A Verilog block's Verilog changed: imported again under its name,
    /// its pins where they were and any new where their direction puts
    /// them. What is wired to it stays wired, port by port, by name. One
    /// step. What was made.
    pub fn edit_block(&mut self, name: &str, source: &str) -> Result<String, JsError> {
        use creda_schem::model::Side;
        let module = self
            .work
            .module(name)
            .ok_or_else(|| JsError::new(&format!("there is no module `{name}`")))?;
        let Some(imported) = &module.verilog else {
            return Err(JsError::new(&format!("`{name}` is not a Verilog block")));
        };
        // Made again from the same module, with the parameters it was
        // given when it was imported: as its netlist's note has them.
        let note: Value = serde_json::from_str(&imported.netlist).unwrap_or_default();
        let made_top = note["creda"]["top"].as_str().map(str::to_owned);
        let params: Vec<(String, String)> = note["creda"]["params"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|each| each.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let pins: Vec<(String, Side)> = module
            .ports
            .iter()
            .map(|port| {
                let side = if port.side.is_left(port.dir) {
                    Side::Left
                } else {
                    Side::Right
                };
                (port.name.clone(), side)
            })
            .collect();
        self.import(
            &format!("{name}.v"),
            source,
            made_top.as_deref(),
            Some(name),
            Some(&pins),
            &params,
        )
        .map_err(|error| JsError::new(&error))
    }

    /// A block of the library of Verilog blocks brought into the project
    /// under `name`, its pins as `pins` says, JSON `[{"name", "side"}]`
    /// (empty: as they come). As JSON: what was made, said, and its name.
    pub fn import_block(
        &mut self,
        file: &str,
        source: &str,
        name: &str,
        pins: &str,
    ) -> Result<String, JsError> {
        use creda_schem::model::Side;
        let pins: Vec<Value> =
            serde_json::from_str(pins).map_err(|error| JsError::new(&error.to_string()))?;
        let placed: Vec<(String, Side)> = pins
            .iter()
            .filter_map(|pin| {
                let side = match pin["side"].as_str()? {
                    "left" => Side::Left,
                    "right" => Side::Right,
                    _ => return None,
                };
                Some((pin["name"].as_str()?.to_owned(), side))
            })
            .collect();
        let keep = (!placed.is_empty()).then_some(placed.as_slice());
        let said = self
            .import(file, source, None, Some(name), keep, &[])
            .map_err(|error| JsError::new(&error))?;
        Ok(json!({"said": said, "block": name}).to_string())
    }

    /// Puts a Verilog block's pins as `pins` says, JSON of each pin in the
    /// order shown, `[{"name", "side": "left" | "right"}]`. One step. What
    /// is to be done by hand after, if anything: wires that could not
    /// follow the pins.
    pub fn arrange_block(&mut self, name: &str, pins: &str) -> Result<String, JsError> {
        let pins: Vec<Value> =
            serde_json::from_str(pins).map_err(|error| JsError::new(&error.to_string()))?;
        let mut placed = Vec::with_capacity(pins.len());
        for pin in &pins {
            let side = match pin["side"].as_str() {
                Some("left") => creda_schem::model::Side::Left,
                Some("right") => creda_schem::model::Side::Right,
                _ => return Err(JsError::new("each pin goes on the left or the right")),
            };
            let name = pin["name"]
                .as_str()
                .ok_or_else(|| JsError::new("each pin has a name"))?;
            placed.push((name.to_owned(), side));
        }
        self.work
            .arrange_verilog(name, &placed)
            .map(Option::unwrap_or_default)
            .map_err(|error| JsError::new(&error))
    }

    pub fn format_verilog(name: &str, text: &str) -> Result<String, JsError> {
        creda_verilog::format(name, text).map_err(|error| JsError::new(&error))
    }

    /// True if a file would be written or removed by a save.
    pub fn dirty(&self) -> bool {
        let (changed, gone) = self.unsaved();
        !changed.is_empty() || !gone.is_empty()
    }

    /// Every file of the project in a zip, inside a folder with the
    /// project's name.
    pub fn zip(&self) -> Vec<u8> {
        let folder = self.folder();
        let files: Vec<(String, Vec<u8>)> = self
            .files()
            .into_iter()
            .map(|(path, text)| (format!("{folder}/{path}"), text.into_bytes()))
            .collect();
        zip::pack(&files)
    }

    /// The project's name as a folder or file name.
    pub fn folder(&self) -> String {
        let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let name: String = self
            .work
            .name()
            .chars()
            .map(|c| if safe(c) { c } else { '_' })
            .collect();
        if name.is_empty() {
            "project".to_owned()
        } else {
            name
        }
    }

    // ---- modules ----

    /// The modules, as JSON: the name of each, whether it is the top
    /// and whether it is on screen.
    pub fn modules(&self) -> String {
        let work = &self.work;
        let list: Vec<Value> = work
            .modules()
            .map(|name| json!({"name": name, "top": name == work.top(), "current": name == work.current(), "verilog": work.is_verilog(name)}))
            .collect();
        Value::from(list).to_string()
    }

    pub fn show_module(&mut self, name: &str) -> Result<(), JsError> {
        refused(self.show(name))
    }

    pub fn add_module(&mut self, name: &str) -> Result<(), JsError> {
        refused(self.add(name))
    }

    pub fn remove_module(&mut self, name: &str) -> Result<(), JsError> {
        refused(self.remove(name))
    }

    pub fn set_top(&mut self, name: &str) -> Result<(), JsError> {
        refused(self.make_top(name))
    }

    /// Gives a module another name: the module, every instance of it,
    /// and its file. One step, which undo takes back as one.
    pub fn rename_module(&mut self, from: &str, to: &str) -> Result<(), JsError> {
        refused(self.rename(from, to))
    }

    // ---- around the canvas ----

    /// What can be put down, as JSON: for each, the tool that does it,
    /// a label, a line about it, the group it belongs to, and whether
    /// it is a preset. In the order of the palette: its groups one
    /// after another.
    pub fn palette(&self) -> String {
        // A preset is a block with its parameters set, such as `nand3`:
        // offered when it is looked for, and not among the rest.
        let entry = |tool: &str, summary: &str, group: &str, preset: bool| {
            // A port is called for what it is, not for its tool.
            let label = match tool {
                "port:in" => "input",
                "port:out" => "output",
                other => other.trim_start_matches("port:"),
            };
            json!({"tool": tool, "label": label, "summary": summary, "group": group, "preset": preset})
        };
        // A state machine takes ports and states; a module with nothing
        // in it yet may become one.
        let module = self.editor().module();
        let state = || {
            entry(
                "state",
                "a state of a state machine: drawn in an empty module, it makes the module one",
                "State machine",
                false,
            )
        };
        if module.fsm.is_some() {
            let list = vec![
                entry(
                    "port:in",
                    "an input: a port the module takes a value in by",
                    "Ports",
                    false,
                ),
                entry(
                    "port:out",
                    "an output: a port the module gives a value out by",
                    "Ports",
                    false,
                ),
                state(),
            ];
            return Value::from(list).to_string();
        }
        let mut list = vec![
            entry(
                "port:in",
                "an input: a port the module takes a value in by",
                "Ports",
                false,
            ),
            entry(
                "port:out",
                "an output: a port the module gives a value out by",
                "Ports",
                false,
            ),
            entry("port:inout", "a port that goes both ways", "Ports", false),
        ];
        if creda_schem::fsm_edit::can_hold(module) {
            list.push(state());
        }
        for block in library::blocks() {
            list.push(entry(block.name, block.summary, block.group, false));
        }
        for (name, block, summary) in library::presets() {
            let group = library::block(block).map_or("Gates", |block| block.group);
            list.push(entry(&name, &summary, group, true));
        }
        for (name, note) in self.work.library_offered() {
            list.push(entry(name, note, "Library", false));
        }
        for name in self.editor().parts().modules() {
            if library::block(name).is_none() && self.work.module(name).is_some() {
                let what = match self.work.is_verilog(name) {
                    true => "a Verilog block of this project",
                    false => "a module of this project",
                };
                list.push(entry(name, what, "Modules", false));
            }
        }
        Value::from(list).to_string()
    }

    /// What can be read and set about what is selected, as JSON.
    pub fn properties(&self) -> String {
        let properties = self.editor().properties();
        let mut fields: Vec<Value> = properties
            .fields
            .iter()
            .map(|field| json!({"key": field.key, "label": field.label, "value": field.value, "hint": field.hint, "choices": field.choices, "fixed": field.fixed}))
            .collect();
        // With nothing selected the properties are the module's, and
        // its name is first among them. Renaming it is the project's
        // to do: its instances in other modules follow.
        // Inside an instance, whether a port or net has a probe is the
        // top module's to say: the probe is on this instance's.
        if self.work.path().is_some_and(|path| !path.is_empty()) {
            for field in fields.iter_mut().filter(|field| field["key"] == "probe") {
                field["value"] = self
                    .work
                    .probe_field(&self.signal_of(&properties.id))
                    .into();
            }
        }
        // With blocks selected, a block can be made of them.
        let editor = self.editor();
        let instances = &editor.module().instances;
        if editor
            .selection()
            .any(|id| instances.iter().any(|each| each.id == id))
        {
            fields.push(json!({"key": MAKE_BLOCK, "label": "make a block named", "value": "", "hint": "of what is selected", "choices": [], "fixed": false}));
        }
        if properties.id.is_empty() && properties.title.starts_with("module ") {
            let name = json!({"key": MODULE_NAME, "label": "name", "value": self.work.current(), "hint": "", "choices": [], "fixed": false});
            fields.insert(0, name);
            // Of a state machine being simulated: what the run has been
            // through, and what it has not yet.
            if let (Some(fsm), Some((states, taken))) = (&editor.module().fsm, &self.visited) {
                let name = |id: &str| {
                    fsm.state(id)
                        .map_or(id.to_owned(), |state| state.name.clone())
                };
                let mut not: Vec<String> = fsm
                    .states
                    .iter()
                    .filter(|state| !states.contains(&state.id))
                    .map(|state| state.name.clone())
                    .collect();
                not.extend(
                    fsm.transitions
                        .iter()
                        .filter(|each| !taken.contains(&each.id))
                        .map(|each| format!("{}→{}", name(&each.from), name(&each.to))),
                );
                let mut value = format!(
                    "{} of {} states, {} of {} transitions",
                    states.len(),
                    fsm.states.len(),
                    taken.len(),
                    fsm.transitions.len()
                );
                if !not.is_empty() {
                    value.push_str(&format!("; not yet: {}", not.join(", ")));
                }
                fields.push(json!({"key": "", "label": "this run has been through", "value": value, "hint": "", "choices": [], "fixed": true}));
            }
        }
        let links: Vec<Value> = properties
            .links
            .iter()
            .map(|link| json!({"role": link.role.name(), "text": link.text, "id": link.id}))
            .collect();
        json!({"title": properties.title, "id": properties.id, "fields": fields, "links": links, "wires": properties.wires}).to_string()
    }

    /// Selects an instance or port by its ID and brings it to the middle
    /// of the canvas: a connection in the properties, clicked.
    pub fn go_to(&mut self, id: &str) {
        self.work.edit(|editor| editor.go_to(id));
    }

    /// Sets one of the properties. Returns false if it was refused; the
    /// status then says why.
    pub fn set(&mut self, id: &str, key: &str, value: &str) -> bool {
        if id.is_empty() && key == MODULE_NAME {
            let from = self.work.current().to_owned();
            return match self.work.rename(&from, value) {
                Ok(()) => true,
                Err(why) => {
                    self.work.say(why);
                    false
                }
            };
        }
        if key == MAKE_BLOCK {
            return match self.work.make_block(value) {
                Ok(()) => true,
                Err(why) => {
                    self.work.say(why);
                    false
                }
            };
        }
        // A machine's state in the waveform: a probe of its state.
        if id.is_empty() && key == "fsm:probe" {
            return self.set(creda_schem::fsm::STATE, "probe", value);
        }
        if key == "probe" {
            let signal = self.signal_of(id);
            return self.work.set_probe(&signal, value);
        }
        self.work.edit(|editor| editor.set(id, key, value))
    }

    /// What is unfinished or wrong, as JSON: a sentence each, and where
    /// on the sheet it is, if it is anywhere.
    /// The state machine on screen set out in tables, as JSON: the
    /// state table, the maps with their sums of products, the codes no
    /// state has, and the encodings side by side; `null` if it is not a
    /// machine, or cannot be tried.
    pub fn machine_tables(&self) -> String {
        let editor = self.editor();
        let module = editor.module();
        let (Some(fsm), Some(analysis)) = (&module.fsm, editor.analysis()) else {
            return "null".to_owned();
        };
        let tables = creda_schem::fsm_tables::tables(module, fsm, &analysis);
        let rows: Vec<Value> = tables
            .rows
            .iter()
            .map(|row| {
                let cells: Vec<Value> = row
                    .cells
                    .iter()
                    .map(|(next, code, shows)| json!({"next": next, "code": code, "shows": shows}))
                    .collect();
                json!({"name": row.name, "code": row.code, "cells": cells})
            })
            .collect();
        let maps: Vec<Value> = tables
            .maps
            .iter()
            .map(|map| {
                json!({
                    "name": map.name,
                    "ones": map.ones,
                    "dont_care": map.dont_care,
                    "equation": creda_schem::fsm_tables::written(&map.terms, &tables.variables),
                    "least": map.least,
                })
            })
            .collect();
        json!({
            "every_way": analysis.every_way,
            "width": tables.width,
            "variables": tables.variables,
            "ways": tables.ways,
            "outputs": tables.outputs,
            "rows": rows,
            "maps": maps,
            "unused": tables.unused,
            "more_unused": tables.more_unused,
            "encodings": tables.encodings,
        })
        .to_string()
    }

    pub fn problems(&self) -> String {
        let list: Vec<Value> = self
            .problem_list()
            .into_iter()
            .map(|(text, at)| json!({"text": text, "at": at.map(|(x, y)| [x, y])}))
            .collect();
        Value::from(list).to_string()
    }

    // ---- simulating ----

    /// The name of the top module, the one that is simulated.
    pub fn top(&self) -> String {
        self.work.top().to_owned()
    }

    /// Everything about the project that the simulator sees, as text:
    /// the modules without their drawing, and which is the top. Two
    /// states of a project with the same text are the same circuit.
    pub fn circuit(&self) -> String {
        let project = self.work.project();
        let mut text = format!("top {}\n", project.top);
        for mut module in project.modules.into_values() {
            module.geometry = Default::default();
            module.note.clear();
            module.probes.clear();
            text.push_str(&write_module(&module));
        }
        text
    }

    /// The probes of the top module in the order of their rows, as
    /// JSON: for each its ID, the key of the port or net it is on,
    /// which is the IDs of the way to it joined by `/`, the name of
    /// that by the way to it, as `big.calc.sum`, and how its value is
    /// written.
    pub fn probes(&self) -> String {
        let rows = self.work.rows().into_iter();
        let project = self.work.project();
        let probes = &project.modules[&project.top].probes;
        let list: Vec<Value> = rows
            .map(|(probe, key, name, radix)| {
                // A machine's state is written by the names of its states;
                // a probe with a set of the module's names, by those.
                let found = probes.iter().find(|each| each.id == probe);
                let set = found.and_then(|each| each.names.as_ref());
                let named = set.and_then(|set| {
                    project.modules[&project.top]
                        .names
                        .iter()
                        .find(|each| each.name == *set)
                });
                let names = match named {
                    Some(set) => set
                        .values
                        .iter()
                        .map(|(value, name)| (*value, name.clone()))
                        .collect(),
                    None => found
                        .filter(|each| each.of == creda_schem::fsm::STATE)
                        .and_then(|each| project.state_names(&each.via))
                        .unwrap_or_default(),
                };
                let mut row =
                    json!({"probe": probe, "of": key, "name": name, "radix": radix_name(radix)});
                if !names.is_empty() {
                    row["names"] = json!(names);
                }
                row
            })
            .collect();
        Value::from(list).to_string()
    }

    /// The top module's probes made what a testbench's `$dumpvars`
    /// named, as one step to undo: JSON, `[[levels, place]]` as a run
    /// gives them. Gives `{"probes": n, "left_out": m}`; or why not.
    pub fn probe_dumps(&mut self, dumps: &str) -> Result<String, JsError> {
        let dumps: Vec<(u32, String)> =
            serde_json::from_str(dumps).map_err(|error| JsError::new(&error.to_string()))?;
        let (probes, left_out) = self
            .work
            .probe_dumps(&dumps, MOST_DUMPED)
            .map_err(|error| JsError::new(&error))?;
        Ok(json!({"probes": probes, "left_out": left_out}).to_string())
    }

    /// Moves a probe of the top module to a place in the order of the
    /// rows. Returns false if it was refused; the status then says why.
    pub fn move_probe(&mut self, probe: &str, index: usize) -> bool {
        self.edit_top(Command::MoveProbe {
            id: probe.to_owned(),
            index,
        })
    }

    pub fn remove_probe(&mut self, probe: &str) -> bool {
        self.edit_top(Command::RemoveProbe {
            id: probe.to_owned(),
        })
    }

    /// Sets how a probe's value is written: `hex`, `binary`, `decimal`
    /// or `signed`.
    pub fn set_radix(&mut self, probe: &str, radix: &str) -> bool {
        let found = RADIXES.iter().find(|(name, _)| *name == radix);
        match found.and_then(|(_, radix)| *radix) {
            Some(radix) => self.edit_top(Command::SetRadix {
                probe: probe.to_owned(),
                radix,
            }),
            None => false,
        }
    }

    /// Shows the signal of a row of the waveform, by its key: goes to
    /// the instance it is in, if that is not where the sheet is, and
    /// selects every wire of it there.
    pub fn select_signal(&mut self, signal: &str) {
        if let Err(why) = self.work.select_row(signal) {
            self.work.say(why);
        }
    }

    /// The probe on the port or net that is selected on the sheet, as
    /// the instance the module is looked at as, if it has one.
    pub fn selected_probe(&self) -> Option<String> {
        self.work.selected_row()
    }

    /// Gives the top module what its ports and nets carry, to draw on
    /// its wires: JSON, the bits of each by its ID.
    pub fn set_values(&mut self, values: &str) -> Result<(), JsError> {
        refused(self.values_from(values))
    }

    /// Gives the state machine on screen what the run has been through:
    /// JSON, `{"states": [...], "transitions": [...]}` by ID, or `null`.
    /// Shown with the next values.
    pub fn set_visited(&mut self, visited: &str) -> Result<(), JsError> {
        refused(self.visited_from(visited))
    }

    /// Takes the values away: the sheet is drawn as when not simulating.
    pub fn clear_values(&mut self) {
        self.visited = None;
        self.show_values(None);
    }

    /// The name of the input of the top module that was pressed on the
    /// sheet since this was last asked, if one was.
    pub fn pressed_input(&mut self) -> Option<String> {
        // Only the top's own inputs are driven by hand: an input of an
        // instance inside is whatever is connected to it.
        let id = self.work.edit(Editor::take_pressed_input)?;
        if self.work.path() != Some(&[]) {
            return None;
        }
        let ports = &self.top_editor().module().ports;
        ports
            .iter()
            .find(|port| port.id == id)
            .map(|port| port.name.clone())
    }

    /// Where an input of the top is on the screen, in pixels from the
    /// sheet's top left, while the top is on the sheet: `[x, y]`, or
    /// nothing if it is not there.
    pub fn input_at(&self, name: &str) -> Vec<f64> {
        if self.work.path() != Some(&[]) {
            return Vec::new();
        }
        let editor = self.top_editor();
        let module = editor.module();
        let Some(port) = module.ports.iter().find(|port| port.name == name) else {
            return Vec::new();
        };
        let Some(place) = module
            .geometry
            .places
            .iter()
            .find(|place| place.of == port.id)
        else {
            return Vec::new();
        };
        let (x, y) = editor
            .view()
            .to_screen((f64::from(place.x), f64::from(place.y)));
        vec![x, y]
    }

    /// The input shown as a button that a press has just begun to hold
    /// down, by its name, while simulating the top: 1 until the pointer
    /// is let go. Asked once.
    pub fn held_input(&mut self) -> Option<String> {
        let id = self.work.edit(Editor::take_held_input)?;
        if self.work.path() != Some(&[]) {
            return None;
        }
        let ports = &self.top_editor().module().ports;
        ports
            .iter()
            .find(|port| port.id == id)
            .map(|port| port.name.clone())
    }

    /// The inputs of the top shown as clocks, by name, as JSON: each is
    /// made a clock as soon as the simulation starts.
    pub fn shown_clocks(&self) -> String {
        let ports = &self.top_editor().module().ports;
        let clocks = ports
            .iter()
            .filter(|port| port.dir == Dir::In && port.show == creda_schem::model::Show::Clock);
        let names: Vec<&str> = clocks.map(|port| port.name.as_str()).collect();
        json!(names).to_string()
    }

    /// The inputs of the top that have a value at the start, by name,
    /// as JSON: `[[name, value]]`, the value in decimal. Each is set to it
    /// as soon as the simulation starts.
    pub fn shown_starts(&self) -> String {
        let ports = &self.top_editor().module().ports;
        let starts: Vec<(&str, String)> = ports
            .iter()
            .filter(|port| port.dir == Dir::In)
            .filter_map(|port| Some((port.name.as_str(), port.start?.to_string())))
            .collect();
        json!(starts).to_string()
    }

    /// The top's ports that have something to say while simulating, as
    /// JSON: `{name: {"note": text, "names": [[value, name]]}}`, the
    /// names those of the set its probe is written with.
    pub fn port_help(&self) -> String {
        let module = self.top_editor().module();
        let mut help = serde_json::Map::new();
        for port in &module.ports {
            let probe = module
                .probes
                .iter()
                .find(|probe| probe.is_own() && probe.of == port.id);
            let set = probe
                .and_then(|probe| probe.names.as_ref())
                .and_then(|set| module.names.iter().find(|each| each.name == *set));
            let names: Vec<(u64, &str)> = set.map_or(Vec::new(), |set| {
                set.values
                    .iter()
                    .map(|(value, name)| (*value, name.as_str()))
                    .collect()
            });
            if port.note.is_empty() && names.is_empty() {
                continue;
            }
            help.insert(
                port.name.clone(),
                json!({"note": port.note, "names": names}),
            );
        }
        Value::from(help).to_string()
    }

    // ---- in and out ----

    /// A double click on the canvas: on an instance of a module it goes
    /// in, and returns true. On anything else it does nothing here.
    pub fn double_click(&mut self, x: f64, y: f64) -> bool {
        self.work.double_click(x, y)
    }

    /// Goes up one, to the module that holds the instance being looked
    /// at. Returns false at the top.
    pub fn leave(&mut self) -> bool {
        self.work.leave()
    }

    /// Shows the module at the end of a path of instance IDs from the
    /// top, as the instance there. The empty path is the top.
    pub fn go(&mut self, path: Vec<String>) -> Result<(), JsError> {
        refused(self.work.go(&path))
    }

    /// The instances of modules below the top, as JSON: a tree.
    pub fn tree(&self) -> String {
        Value::from(self.tree_under(self.work.top(), &[], 0)).to_string()
    }

    /// What names the level being looked at to the simulator: the IDs
    /// of the path joined by `/`, empty for the top. Nothing when the
    /// module on screen is looked at as no instance.
    pub fn sim_path(&self) -> Option<String> {
        self.work.path().map(|path| path.join("/"))
    }

    /// Brings a point of the sheet to the middle of the canvas.
    pub fn look_at(&mut self, x: i32, y: i32) {
        self.work.edit(|editor| editor.show((x, y)));
    }

    // ---- the canvas ----

    /// Tells the project the size of the canvas, in CSS pixels.
    pub fn resize(&mut self, width: f64, height: f64) {
        self.work.resize(width, height);
    }

    /// A button went down: 0 the left, 1 the middle, 2 the right; with
    /// Shift or Ctrl (Cmd) held.
    pub fn pointer_down(&mut self, x: f64, y: f64, button: u8, shift: bool, ctrl: bool) {
        let button = match button {
            0 => Button::Left,
            1 => Button::Middle,
            _ => Button::Right,
        };
        self.work
            .edit(|editor| editor.pointer_down_with(x, y, button, Held { shift, ctrl }));
    }

    pub fn pointer_move(&mut self, x: f64, y: f64) {
        self.work.edit(|editor| editor.pointer_move(x, y));
    }

    /// While simulating, what the wire under a point of the canvas
    /// carries, as JSON: `{"name", "width", "bits", "value", "text"}`,
    /// the value as the sheet writes it (one bit as it is, more in hex),
    /// and the text to show: a bus its range and its value in hex, in
    /// groups of two bytes, `[31:0] ABCD 1234`; a bit its value; then the
    /// value's name, where the net's probe is written with a set of names
    /// that has one. `null` off the wires or while not simulating.
    pub fn carried_at(&self, x: f64, y: f64) -> String {
        let editor = self.work.editor();
        match editor.carried_at(x, y) {
            Some((net, name, bits)) => {
                let value = creda_schem::draw::written(&bits);
                let module = editor.module();
                let probe = module
                    .probes
                    .iter()
                    .find(|probe| probe.is_own() && probe.of == net);
                let set = probe
                    .and_then(|probe| probe.names.as_ref())
                    .and_then(|set| module.names.iter().find(|each| each.name == *set));
                let code = (bits.len() <= 64)
                    .then(|| u64::from_str_radix(&bits, 2).ok())
                    .flatten();
                let named = set.zip(code).and_then(|(set, code)| set.values.get(&code));
                let text = match named {
                    Some(named) => format!("{} {named}", carried_text(&bits, &value)),
                    None => carried_text(&bits, &value),
                };
                json!({
                    "name": name,
                    "width": bits.len(),
                    "text": text,
                    "value": value,
                    "bits": bits,
                })
                .to_string()
            }
            None => "null".to_owned(),
        }
    }

    /// The pointer has gone off the sheet: what is being placed is not
    /// drawn until it comes back.
    pub fn pointer_away(&mut self) {
        self.work.edit(Editor::pointer_away);
    }

    pub fn pointer_up(&mut self, x: f64, y: f64) {
        self.work.edit(|editor| editor.pointer_up(x, y));
    }

    /// Zooms about a point of the screen.
    pub fn wheel(&mut self, x: f64, y: f64, factor: f64) {
        self.work.edit(|editor| editor.wheel(x, y, factor));
    }

    /// Moves the sheet by a distance on the screen, in CSS pixels, as a
    /// trackpad's two finger scroll does: what was under the pointer
    /// goes with it.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.work.edit(|editor| editor.view_mut().pan(dx, dy));
    }

    /// The menu a right click with the select tool asked for, once, as
    /// JSON: where it was asked for, and its items, each with a label,
    /// the key that does the same, and whether it can be done now. Null
    /// if none was asked for. An item is done by giving its key to
    /// `key`.
    pub fn context_menu(&mut self) -> String {
        let Some((x, y)) = self.work.edit(Editor::take_menu) else {
            return "null".to_owned();
        };
        let editor = self.editor();
        let any = editor.selection().next().is_some();
        let item = |label: &str, key: &str, ctrl: bool, shift: bool, shown: &str, on: bool| json!({"label": label, "key": key, "ctrl": ctrl, "shift": shift, "shown": shown, "on": on});
        let mut items = Vec::new();
        if any {
            items.push(item("Rotate", "r", false, false, "R", editor.turnable()));
            items.push(item("Delete", "Delete", false, false, "Del", true));
            items.push(item("Cut", "x", true, false, "Ctrl+X", true));
            items.push(item("Copy", "c", true, false, "Ctrl+C", true));
            items.push(item("Duplicate", "d", true, false, "Ctrl+D", true));
            if self.work.enterable() {
                items.push(item("Go into", "Enter", false, false, "Enter", true));
            }
            if let Some(on) = self.work.probed() {
                let label = if on { "Remove probe" } else { "Probe" };
                items.push(item(label, "p", false, false, "P", true));
            }
            items.push(json!(null));
        }
        if self.work.path().is_some_and(|path| !path.is_empty()) {
            items.push(item("Go up", "u", false, false, "U", true));
        }
        items.push(item(
            "Paste",
            "v",
            true,
            false,
            "Ctrl+V",
            self.work.can_paste(),
        ));
        items.push(item(
            "Undo",
            "z",
            true,
            false,
            "Ctrl+Z",
            self.work.can_undo(),
        ));
        items.push(item(
            "Redo",
            "z",
            true,
            true,
            "Ctrl+Shift+Z",
            self.work.can_redo(),
        ));
        items.push(item("Select all", "a", true, false, "Ctrl+A", true));
        items.push(item("Show everything", "f", false, false, "F", true));
        json!({"x": x, "y": y, "items": items}).to_string()
    }

    /// A key, by its name as the browser gives it. Returns whether it
    /// meant anything.
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool) -> bool {
        self.work.key(key, ctrl, shift)
    }

    /// Chooses a tool: `select`, `wire`, `port:in`, `port:out`, or the
    /// name of a block or module to place.
    pub fn set_tool(&mut self, tool: &str) {
        let tool = match tool {
            "select" => Tool::Select,
            "wire" => Tool::Wire,
            "port:in" => Tool::Port(Dir::In),
            "port:out" => Tool::Port(Dir::Out),
            "port:inout" => Tool::Port(Dir::InOut),
            block => Tool::Place(block.to_owned()),
        };
        self.work.edit(|editor| editor.set_tool(tool));
    }

    pub fn undo(&mut self) {
        self.work.undo();
    }

    pub fn redo(&mut self) {
        self.work.redo();
    }

    /// Shows everything.
    pub fn fit(&mut self) {
        self.work.edit(Editor::fit);
    }

    /// Pixels per grid unit.
    pub fn zoom(&self) -> f64 {
        self.editor().view().zoom
    }

    /// The sheet point at the top left of the screen.
    pub fn origin_x(&self) -> f64 {
        self.editor().view().origin.0
    }

    pub fn origin_y(&self) -> f64 {
        self.editor().view().origin.1
    }

    /// A short account of the editor, as JSON: the module on screen,
    /// the tool, what is selected, the pin under the pointer, why the
    /// last gesture was refused, how much there is in the module, and a
    /// number that changes whenever the project may have.
    pub fn status(&self) -> String {
        let editor = self.editor();
        let status = editor.status();
        let module = editor.module();
        json!({
            "module": self.work.current(),
            // The instance it is looked at as: the IDs from the top, or
            // null for none; the names on the way; and, for none, the
            // ways there are in.
            "path": self.work.path(),
            "trail": self.work.trail().into_iter().map(|(name, of)| json!({"name": name, "of": of})).collect::<Vec<_>>(),
            "ways": match self.work.path() {
                Some(_) => Vec::new(),
                None => self.work.ways_to(self.work.current(), 12).into_iter().map(|(path, label)| json!({"path": path, "label": label})).collect(),
            },
            "tool": status.tool,
            "selection": status.selection,
            "hover": status.hover,
            "message": status.message.or_else(|| self.work.message().map(str::to_owned)),
            "wiring": status.wiring,
            // Whether the module on screen is a state machine.
            "machine": module.fsm.is_some(),
            "canUndo": self.work.can_undo(),
            "canRedo": self.work.can_redo(),
            "instances": module.instances.len(),
            "wires": module.geometry.wires.len(),
            "nets": module.nets.len(),
            "revision": self.work.revision(),
        })
        .to_string()
    }

    /// Paints the module on screen, and returns how many items it
    /// painted.
    pub fn draw(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        pixel_ratio: f64,
    ) -> Result<u32, JsValue> {
        let items = self.editor().items();
        canvas::draw(context, &items, self.editor().view().size, pixel_ratio)?;
        Ok(items.len() as u32)
    }

    /// The module on screen as an SVG picture: all of it, at the sheet's
    /// usual size, without the grid, the selection or a run's values.
    pub fn svg(&self) -> Result<String, JsError> {
        let (items, size) = self.picture()?;
        Ok(canvas::svg(&items, size))
    }

    /// The size in pixels of the module's picture, `[width, height]`, at
    /// one pixel ratio: a canvas for [`Project::draw_picture`] is this
    /// times its ratio.
    pub fn picture_size(&self) -> Result<Vec<f64>, JsError> {
        let (_, (width, height)) = self.picture()?;
        Ok(vec![width, height])
    }

    /// Paints the module's picture, as [`Project::svg`] draws it, on a
    /// canvas of [`Project::picture_size`] times `pixel_ratio`: for a PNG.
    pub fn draw_picture(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        pixel_ratio: f64,
    ) -> Result<(), JsValue> {
        let (items, size) = self.picture()?;
        canvas::draw(context, &items, size, pixel_ratio)
    }

    /// The module on screen as a Verilog file of its own: it, and the
    /// library's blocks it places.
    pub fn module_verilog(&self) -> Result<String, JsError> {
        creda_schem::hdl::write_alone(&self.work.project(), self.work.current())
            .map_err(|error| JsError::new(&error))
    }

    /// The name of the module on screen.
    pub fn module_name(&self) -> String {
        self.work.current().to_owned()
    }

    /// The display list as text, an item to a line.
    pub fn display_list(&self) -> String {
        dump(&self.editor().items())
    }
}

impl Project {
    /// The module's picture at the sheet's usual zoom: its display list and
    /// size.
    fn picture(&self) -> Result<(Vec<creda_schem::draw::Item>, (f64, f64)), JsError> {
        const ZOOM: f64 = 16.0;
        self.editor().picture(ZOOM).ok_or_else(|| {
            JsError::new(&format!("{} has nothing drawn in it", self.work.current()))
        })
    }
}

/// What a wire carries as the sheet's hover says it: a bus as its range
/// and its hex digits, the letters capital, in groups of four from the
/// right, `[31:0] ABCD 1234`; a bit as it is. `x`, `z` and the `X` of a
/// digit with a mix of them are as the sheet writes them.
fn carried_text(bits: &str, value: &str) -> String {
    if bits.len() <= 1 {
        return value.to_owned();
    }
    let digits: Vec<char> = value
        .chars()
        .map(|digit| match digit {
            'a'..='f' => digit.to_ascii_uppercase(),
            other => other,
        })
        .collect();
    let first = match digits.len() % 4 {
        0 => 4,
        some => some,
    };
    let mut groups = vec![digits[..first].iter().collect::<String>()];
    groups.extend(digits[first..].chunks(4).map(|four| four.iter().collect()));
    format!("[{}:0] {}", bits.len() - 1, groups.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = SAMPLE[1].1;

    fn sample() -> Project {
        Project::sample(640.0, 400.0, 1.0)
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn the_demo_opens_whole_and_sound() {
        let project = Project::demo(1280.0, 720.0, 1.0);
        assert!(!project.dirty());
        // Its counter counts from the start, with no reset pressed.
        assert!(project.powers_up_zero());
        assert!(!sample().powers_up_zero());
        assert_eq!(project.problems(), "[]");
        assert_eq!(project.file("modules/alu_demo.ron").unwrap(), ALU_DEMO[1].1);
        // The counter is the library's own.
        assert_eq!(
            ALU_DEMO[2].1,
            include_str!("../../../library/modules/counter.ron")
        );
    }

    #[test]
    fn a_wire_says_what_it_carries_while_simulating() {
        let mut project = Project::demo(1280.0, 720.0, 1.0);
        // Half a unit along the first wire of a net, from its start.
        let on = |project: &Project, net: &str| {
            let wires = &project.editor().module().geometry.wires;
            let path = &wires.iter().find(|wire| wire.net == net).unwrap().path;
            let (from, to) = (path[0], path[1]);
            let step = |a: i32, b: i32| f64::from(a) + 0.5 * f64::from((b - a).signum());
            (step(from.0, to.0), step(from.1, to.1))
        };
        let at = |project: &Project, sheet: (f64, f64)| {
            let (x, y) = project.editor().view().to_screen(sheet);
            json(&project.carried_at(x, y))
        };
        let op = on(&project, "p_op");
        assert_eq!(at(&project, op), Value::Null, "not simulating");
        let bits = [("p_op", "1100"), ("n_opsdone", "1"), ("p_mode", "01")]
            .map(|(id, bits)| (id.to_owned(), bits.to_owned()))
            .into();
        project.show_values(Some(Values {
            bits,
            ..Values::default()
        }));
        assert_eq!(
            at(&project, op),
            json(r#"{"name": "op", "width": 4, "bits": "1100", "value": "c", "text": "[3:0] C"}"#)
        );
        assert_eq!(
            at(&project, on(&project, "n_opsdone")),
            json(r#"{"name": "ops_done", "width": 1, "bits": "1", "value": "1", "text": "1"}"#)
        );
        // A value with a name in the set its probe is written with: named.
        assert_eq!(
            at(&project, on(&project, "p_mode"))["text"],
            "[1:0] 1 counted"
        );
        // Written in groups of two bytes from the right, capitals.
        let text = |bits: &str| carried_text(bits, &creda_schem::draw::written(bits));
        let word = "10101011110011010001001000110100";
        assert_eq!(text(word), "[31:0] ABCD 1234");
        assert_eq!(text(&word[8..]), "[23:0] CD 1234");
        assert_eq!(text("0001001000110100"), "[15:0] 1234");
        assert_eq!(text("101"), "[2:0] 5");
        assert_eq!(text("xxxx0000zzzz10x1"), "[15:0] x0zX");
        // Off the wires, and on a wire with no value: nothing.
        assert_eq!(at(&project, (-50.0, -50.0)), Value::Null);
        let a = on(&project, "p_a");
        assert_eq!(at(&project, a), Value::Null);
    }

    #[test]
    fn the_demo_says_what_its_ports_are() {
        let project = Project::demo(1280.0, 720.0, 1.0);
        let help = json(&project.port_help());
        assert_eq!(
            help["mode"]["names"],
            json(r#"[[0, "typed"], [1, "counted"], [2, "random"], [3, "random"]]"#)
        );
        assert!(help["en"]["note"].as_str().unwrap().contains("stops them"));
        assert_eq!(help["en"]["names"], json("[]"));
        assert_eq!(json(&project.shown_starts()), json(r#"[["en", "1"]]"#));
        // Every port has a note.
        assert_eq!(help.as_object().unwrap().len(), 12);
    }

    #[test]
    fn the_sample_opens_fitted() {
        let mut project = sample();
        // The same list the golden file of creda_schem holds.
        let golden = include_str!("../../creda_schem/tests/golden/counter.txt");
        assert_eq!(project.display_list(), golden);
        assert_eq!(project.file("modules/counter.ron").unwrap(), COUNTER);
        assert_eq!(project.file("creda.toml").unwrap(), SAMPLE[0].1);
        assert!(!project.dirty());
        assert_eq!(project.problems(), "[]");

        // Far enough in that the pin names that appear do not make up
        // for what has gone off screen.
        let before = project.editor().items().len();
        project.wheel(320.0, 200.0, 30.0);
        assert!(
            project.editor().items().len() < before,
            "zoomed in, less is on screen"
        );
        project.resize(640.0, 400.0);
        project.fit();
        let text = |project: &Project| -> f64 {
            let items = project.editor().items();
            let sizes = items.iter().filter_map(|item| match item {
                creda_schem::draw::Item::Text { size, .. } => Some(*size),
                _ => None,
            });
            sizes.sum()
        };
        let small = text(&project);
        project.resize(1280.0, 720.0);
        project.fit();
        assert!(text(&project) > small, "larger, so the text is larger");
    }

    #[test]
    fn the_page_is_told_what_it_needs() {
        let mut project = sample();
        assert_eq!(
            json(&project.status()),
            json!({"module": "counter", "tool": "select", "selection": [], "hover": null, "message": null, "wiring": false, "machine": false, "canUndo": false, "canRedo": false, "instances": 4, "wires": 9, "nets": 2, "revision": 0, "path": [], "trail": [{"name": "counter", "of": "counter"}], "ways": []})
        );
        // Select the clock port and try to delete it.
        let zoom = project.zoom();
        let (x, y) = (
            (1.2 - project.origin_x()) * zoom,
            (10.0 - project.origin_y()) * zoom,
        );
        project.pointer_down(x, y, 0, false, false);
        project.pointer_up(x, y);
        assert!(project.key("Delete", false, false));
        let status = json(&project.status());
        assert_eq!(status["selection"], json!(["p_clk"]));
        assert_eq!(
            status["message"],
            "`p_clk` is still connected to instance `count`"
        );
        let properties = json(&project.properties());
        assert_eq!(properties["title"], "port clk");
        assert_eq!(
            properties["fields"][1],
            json!({"key": "dir", "label": "direction", "value": "in", "hint": "", "choices": ["in", "out", "inout"], "fixed": false})
        );
        // A property set changes the file and the revision.
        assert!(project.set("p_clk", "name", "clock"));
        assert_eq!(json(&project.status())["revision"], 1);
        assert_eq!(project.changed_files(), ["modules/counter.ron"]);
        assert!(
            project
                .file("modules/counter.ron")
                .unwrap()
                .contains(r#"name: "clock""#)
        );

        project.set_tool("port:out");
        assert_eq!(json(&project.status())["tool"], "port:out");
        project.set_tool("add");
        assert_eq!(json(&project.status())["tool"], "add");

        let palette = json(&project.palette());
        let palette = palette.as_array().unwrap();
        // Three ports, every block, every preset, and the library's
        // modules but its top and the counter, which the project has.
        assert_eq!(
            palette.len(),
            3 + library::blocks().len()
                + library::presets().len()
                + library_project().modules.len()
                - 2
        );
        let of = |tool: &str| palette.iter().find(|entry| entry["tool"] == tool);
        assert_eq!(of("clock_divider").unwrap()["group"], "Library");
        // Not the library's top; and not the counter, the module on screen.
        assert!(of("everything").is_none() && of("counter").is_none());
        assert_eq!(
            palette[0],
            json!({"tool": "port:in", "label": "input", "summary": "an input: a port the module takes a value in by", "group": "Ports", "preset": false})
        );
        // In groups, one after another, and a preset is marked as one.
        let of = |tool: &str| palette.iter().find(|entry| entry["tool"] == tool).unwrap();
        assert_eq!(
            (&of("nand")["group"], &of("nand")["preset"]),
            (&json!("Gates"), &json!(false))
        );
        assert_eq!(
            of("nand3"),
            &json!({"tool": "nand3", "label": "nand3", "summary": "nand with 3 inputs", "group": "Gates", "preset": true})
        );
        assert_eq!(of("xor64")["summary"], "xor of two buses of 64 bits");
        assert_eq!(of("add")["group"], "Arithmetic");
        assert_eq!(of("reg")["group"], "Storage");
        let groups: Vec<&str> = palette
            .iter()
            .map(|entry| entry["group"].as_str().unwrap())
            .collect();
        let mut order = groups.clone();
        order.dedup();
        assert_eq!(order[0], "Ports");
        assert!(order.contains(&"Gates") && order.contains(&"Bus"));
        // A preset placed is the block it is, with the parameter set.
        project.set_tool("nor4");
        project.pointer_down(300.0, 300.0, 0, false, false);
        project.pointer_up(300.0, 300.0);
        let properties = json(&project.properties());
        assert_eq!(properties["title"], "instance nor_0");
        let inputs = properties["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["key"] == "param:INPUTS");
        assert_eq!(inputs.unwrap()["value"], "4");
    }

    #[test]
    fn simulating_goes_through_the_project() {
        let mut project = sample();
        // Large enough for the values to be written.
        project.resize(1280.0, 720.0);
        project.fit();
        let circuit = project.circuit();
        assert!(circuit.starts_with("top counter\nModule(\n  name: \"counter\",\n  params: ["));
        assert!(!circuit.contains("Wire(") && !circuit.contains("Place("));
        assert_eq!(project.top(), "counter");

        // A wire removed or a port moved is the same circuit; a
        // connection removed is another.
        let zoom = project.zoom();
        let at = |x: f64, y: f64, project: &Project| {
            (
                (x - project.origin_x()) * zoom,
                (y - project.origin_y()) * zoom,
            )
        };
        let (x, y) = at(10.0, 8.0, &project);
        project.pointer_down(x, y, 0, false, false);
        project.pointer_up(x, y);
        project.key("Delete", false, false);
        assert_eq!(json(&project.status())["wires"], 8);
        assert_eq!(project.circuit(), circuit);
        assert!(project.set("", "note", "another note"));
        assert_eq!(project.circuit(), circuit, "a note is not the circuit");
        assert!(project.set("n_next", "name", "sum"));
        assert_ne!(
            project.circuit(),
            circuit,
            "a name is: values are found by it"
        );
        project.undo();
        assert_eq!(project.circuit(), circuit);

        // Values go to the top module's sheet, and come off again.
        let plain = project.display_list();
        assert!(project.pressed_input().is_none());
        project
            .values_from(r#"{"p_en": "1", "p_q": "00001111"}"#)
            .unwrap();
        let live = project.display_list();
        assert!(
            live.contains("line one ") && live.contains("text live ") && live.contains("\"0f\"")
        );
        // A press on `en` while values are shown is a press of the input.
        let (x, y) = at(1.2, 12.0, &project);
        project.pointer_down(x, y, 0, false, false);
        project.pointer_up(x, y);
        assert_eq!(project.pressed_input().as_deref(), Some("en"));
        assert_eq!(project.pressed_input(), None);
        project.key("Escape", false, false);
        project.clear_values();
        assert_eq!(project.display_list(), plain);
        assert!(project.values_from("not json").is_err());

        // Without its register nothing drives `q`, which the adder and
        // the output read: said as a problem, not refused.
        let (x, y) = at(24.0, 9.5, &project);
        project.pointer_down(x, y, 0, false, false);
        project.pointer_up(x, y);
        project.key("Delete", false, false);
        let problems = json(&project.problems());
        let texts: Vec<&str> = problems
            .as_array()
            .unwrap()
            .iter()
            .map(|problem| problem["text"].as_str().unwrap())
            .collect();
        assert!(
            texts.contains(&"8 bits are read and driven by nothing; simulated, they are Z"),
            "{texts:?}"
        );
    }

    #[test]
    fn probes_are_the_projects_and_not_the_circuits() {
        let mut project = sample();
        let circuit = project.circuit();
        assert_eq!(project.probes(), "[]");
        assert!(project.set("p_q", "probe", "hex"));
        assert!(project.set("n_next", "probe", "signed"));
        let probes = json(&project.probes());
        let ids: Vec<String> = probes
            .as_array()
            .unwrap()
            .iter()
            .map(|probe| probe["probe"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            probes,
            json!([
                {"probe": ids[0], "of": "p_q", "name": "q", "radix": "hex"},
                {"probe": ids[1], "of": "n_next", "name": "next", "radix": "signed"},
            ])
        );
        // A probe changes the file, and the format it is in, and not
        // what is simulated.
        assert_eq!(project.circuit(), circuit);
        assert_eq!(
            project.changed_files(),
            ["creda.toml", "modules/counter.ron"]
        );
        assert!(
            project
                .file("creda.toml")
                .unwrap()
                .ends_with("format = 2\n")
        );
        // What is selected on the sheet has a probe, or has not; and a
        // signal is selected whole from outside, as a row does it.
        assert_eq!(project.selected_probe(), None);
        project.select_signal("p_q");
        assert_eq!(
            json(&project.status())["selection"],
            json!(["p_q", "w_q", "w_qall", "w_qfb"])
        );
        assert_eq!(project.selected_probe().as_deref(), Some(ids[0].as_str()));
        project.select_signal("p_clk");
        assert_eq!(project.selected_probe(), None, "clk has no probe");
        // From the waveform: moved, written another way, removed.
        assert!(project.move_probe(&ids[1], 0));
        assert!(project.set_radix(&ids[0], "binary"));
        assert_eq!(json(&project.probes())[0]["name"], "next");
        assert_eq!(json(&project.probes())[1]["radix"], "binary");
        assert!(!project.set_radix(&ids[0], "octal"));
        assert!(!project.move_probe("b_gone", 0));
        assert!(project.remove_probe(&ids[0]));
        assert!(project.remove_probe(&ids[1]));
        // With the last probe gone it is format 1 again, as it was read.
        assert!(!project.dirty());
        // A project with probes goes through its files unchanged.
        project.undo();
        let files: Vec<(String, String)> = project.files().into_iter().collect();
        let again = Project::load(&files, 640.0, 400.0, 3).unwrap();
        assert!(!again.dirty());
        assert_eq!(again.probes(), project.probes());
    }

    #[test]
    fn what_is_wrong_in_the_files_is_said() {
        let open = |files: &[(&str, &str)]| {
            let files: Vec<(String, String)> = files
                .iter()
                .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
                .collect();
            Project::load(&files, 640.0, 400.0, 1)
        };
        let error = |files: &[(&str, &str)]| open(files).err().unwrap();
        assert_eq!(
            error(&[SAMPLE[1]]),
            "there is no `creda.toml`, so this is not a project"
        );
        assert_eq!(
            error(&[SAMPLE[0]]),
            "creda.toml: the top module `counter` has no file in modules/"
        );
        let cut = error(&[SAMPLE[0], ("modules/counter.ron", "Module(")]);
        assert!(cut.starts_with("modules/counter.ron: 1:"), "{cut}");
        let twice = COUNTER.replace(r#"id: "u_one""#, r#"id: "u_inc""#);
        assert_eq!(
            error(&[SAMPLE[0], ("modules/counter.ron", &twice)]),
            "modules/counter.ron: the ID `u_inc` is used more than once"
        );

        // A drawing that disagrees with its netlist opens, and says so.
        let crossed = COUNTER.replace(
            r#"Wire(id: "w_one", net: "n_one""#,
            r#"Wire(id: "w_one", net: "n_next""#,
        );
        let project = open(&[SAMPLE[0], ("modules/counter.ron", &crossed)]).unwrap();
        let problems = json(&project.problems());
        assert_eq!(
            problems[0],
            json!({"text": "a wire of `next` reaches inc.B at (12, 8), which is connected to `one`", "at": null})
        );

        // Comments will be lost, and the person is told; the file would
        // be written differently, so the project has something to save.
        let commented = format!("// by hand\n{COUNTER}");
        let mut project = open(&[
            ("work/counter/creda.toml", SAMPLE[0].1),
            ("work/counter/modules/counter.ron", &commented),
            ("work/counter/modules/notes.txt", "not a module"),
            ("work/creda.toml.bak", "not this"),
        ])
        .unwrap();
        assert_eq!(
            json(&project.problems()),
            json!([{"text": "modules/counter.ron has comments, which are not kept when it is saved; a `note` is", "at": null}])
        );
        assert_eq!(project.changed_files(), ["modules/counter.ron"]);
        project.mark_saved();
        assert!(!project.dirty());
        assert_eq!(project.problems(), "[]");
    }

    #[test]
    fn modules_come_and_go() {
        let mut project = sample();
        project.add("pair").unwrap();
        assert_eq!(
            json(&project.modules()),
            json!([{"name": "counter", "top": true, "current": false, "verilog": false}, {"name": "pair", "top": false, "current": true, "verilog": false}])
        );
        assert_eq!(
            project.changed_files(),
            ["modules/pair.ron"],
            "a new module is a new file and nothing else"
        );
        for (name, reason) in [
            ("pair", "there is already a module `pair`"),
            ("add", "`add` is a block of the library"),
            (
                "2x",
                "`2x` cannot name a module: letters, digits and `_`, not starting with a digit",
            ),
            (
                "a/b",
                "`a/b` cannot name a module: letters, digits and `_`, not starting with a digit",
            ),
        ] {
            assert_eq!(project.add(name).unwrap_err(), reason);
        }

        // The counter is in the palette of the new module, and not in
        // its own.
        let has = |project: &Project, label: &str| {
            let palette = json(&project.palette());
            let labels = palette.as_array().unwrap().iter();
            labels.into_iter().any(|entry| entry["label"] == label)
        };
        assert!(has(&project, "counter") && !has(&project, "pair"));
        // Two counters, by the pointer.
        project.set_tool("counter");
        let zoom = project.zoom();
        for x in [4.0, 14.0] {
            // With shift, so that the tool stays for the second.
            project.pointer_down(x * zoom, 4.0 * zoom, 0, true, false);
            project.pointer_up(x * zoom, 4.0 * zoom);
        }
        assert_eq!(json(&project.status())["instances"], 2);
        // Nothing drives their inputs yet, and the page is told.
        project.make_top("pair").unwrap();
        let problems = json(&project.problems());
        let last = problems.as_array().unwrap().last().unwrap()["text"]
            .as_str()
            .unwrap();
        assert!(
            last.starts_with("not yet a circuit: module `pair`: "),
            "{last}"
        );
        assert_eq!(
            project.file("creda.toml").unwrap(),
            "name = \"counter\"\ntop = \"pair\"\nformat = 1\n"
        );

        // What is used, or is the top, stays.
        assert_eq!(
            project.remove("counter").unwrap_err(),
            "`counter` is used in `pair`"
        );
        assert_eq!(
            project.remove("pair").unwrap_err(),
            "`pair` is the top module; make another the top first"
        );
        assert_eq!(
            project.remove("gone").unwrap_err(),
            "there is no module `gone`"
        );

        // The counter's ports change while it is on screen; back in the
        // pair, its symbol has changed with them.
        project.show("pair").unwrap();
        let before = project.display_list();
        project.show("counter").unwrap();
        // Neither can go in the counter: not itself, and not the pair,
        // which holds it.
        assert!(!has(&project, "pair") && !has(&project, "counter"));
        assert!(project.set("p_wrap", "name", "full"));
        project.show("pair").unwrap();
        let after = project.display_list();
        assert_ne!(after, before);
        assert!(
            after.contains("\"full\"") && !after.contains("\"wrap\""),
            "{after}"
        );

        // Saved, then a module removed: one file to remove.
        project.make_top("counter").unwrap();
        project.mark_saved();
        project.show("counter").unwrap();
        project.remove("pair").unwrap();
        assert_eq!(project.removed_files(), ["modules/pair.ron"]);
        assert!(project.changed_files().is_empty());
        assert!(project.dirty());
        // Undo is the project's: it brings the module back, with what
        // was in it, and puts it on screen.
        project.undo();
        let status = json(&project.status());
        assert_eq!(
            (&status["module"], &status["instances"], &status["message"]),
            (&json!("pair"), &json!(2), &json!("undone in `pair`"))
        );
        assert!(!project.dirty());
        project.redo();
        assert_eq!(json(&project.status())["module"], "counter");
        assert_eq!(project.removed_files(), ["modules/pair.ron"]);
    }

    #[test]
    fn the_page_is_told_where_it_is_in_the_design() {
        let mut project = Project::load(
            &LEVELS.map(|(path, text)| (path.to_owned(), text.to_owned())),
            800.0,
            600.0,
            1,
        )
        .unwrap();
        let at = |project: &Project| {
            let status = json(&project.status());
            (
                status["module"].clone(),
                status["path"].clone(),
                status["trail"].clone(),
                status["ways"].clone(),
            )
        };
        assert_eq!(
            at(&project),
            (
                json!("levels"),
                json!([]),
                json!([{"name": "levels", "of": "levels"}]),
                json!([])
            )
        );
        assert_eq!(project.sim_path().as_deref(), Some(""));
        // The tree of what is under the top.
        let tree = json(&project.tree());
        let names = |nodes: &Value| -> Vec<String> {
            let nodes = nodes.as_array().unwrap().iter();
            nodes
                .map(|node| format!("{} {} {}", node["name"], node["of"], node["path"]))
                .collect()
        };
        assert_eq!(
            names(&tree),
            [
                "\"big\" \"acc\" [\"u_big\"]",
                "\"little\" \"acc\" [\"u_small\"]"
            ]
        );
        assert_eq!(
            names(&tree[1]["children"]),
            ["\"calc\" \"step\" [\"u_small\",\"u_calc\"]"]
        );
        assert_eq!(tree[0]["current"], false);

        // Values go to what is on screen, as the instance it is.
        project.values_from(r#"{"p_wide": "00000001"}"#).unwrap();
        assert!(project.editor().values().is_some());
        project.go(vec!["u_small".into(), "u_calc".into()]).unwrap();
        assert_eq!(project.sim_path().as_deref(), Some("u_small/u_calc"));
        assert_eq!(
            json(&project.status())["trail"].as_array().unwrap().len(),
            3
        );
        assert_eq!(json(&project.tree())[1]["children"][0]["current"], true);
        assert!(
            project.editor().values().is_none(),
            "none yet for this level"
        );
        project.values_from(r#"{"n_sum": "0010"}"#).unwrap();
        assert!(project.editor().values().is_some());
        assert!(
            project
                .work()
                .editor_of("levels")
                .unwrap()
                .values()
                .is_none()
        );
        assert!(project.leave());
        assert_eq!(project.sim_path().as_deref(), Some("u_small"));
        assert!(project.work().editor_of("step").unwrap().values().is_none());

        // Looked at as no instance, a module takes no values, and the
        // ways in are told.
        project.show("step").unwrap();
        let (module, path, trail, ways) = at(&project);
        assert_eq!(
            (module, path, trail),
            (json!("step"), Value::Null, json!([]))
        );
        let mut labels: Vec<&str> = ways
            .as_array()
            .unwrap()
            .iter()
            .map(|way| way["label"].as_str().unwrap())
            .collect();
        labels.sort_unstable();
        assert_eq!(labels, ["big.calc", "little.calc"]);
        assert_eq!(project.sim_path(), None);
        project.values_from(r#"{"n_sum": "0010"}"#).unwrap();
        assert!(project.editor().values().is_none());

        // A press on an input port changes it only at the top: inside,
        // an input is whatever is connected to it.
        let press = |project: &mut Project, x: f64, y: f64| {
            let (zoom, ox, oy) = (project.zoom(), project.origin_x(), project.origin_y());
            let at = ((x - ox) * zoom, (y - oy) * zoom);
            project.pointer_down(at.0, at.1, 0, false, false);
            project.pointer_up(at.0, at.1);
            project.pressed_input()
        };
        project.go(Vec::new()).unwrap();
        project.values_from("{}").unwrap();
        assert_eq!(press(&mut project, 1.2, 6.0).as_deref(), Some("rst"));
        project.go(vec!["u_big".into()]).unwrap();
        project.values_from("{}").unwrap();
        assert_eq!(press(&mut project, 1.2, 15.0), None, "rst of the instance");
        // A double click goes in, by the page's own call.
        project.go(Vec::new()).unwrap();
        let (zoom, ox, oy) = (project.zoom(), project.origin_x(), project.origin_y());
        assert!(project.double_click((22.0 - ox) * zoom, (15.5 - oy) * zoom));
        assert_eq!(json(&project.status())["path"], json!(["u_small"]));
    }

    #[test]
    fn a_probe_inside_an_instance_is_set_and_shown_from_its_properties() {
        let mut project = Project::load(
            &LEVELS.map(|(path, text)| (path.to_owned(), text.to_owned())),
            800.0,
            600.0,
            1,
        )
        .unwrap();
        let probe = |project: &Project| {
            let properties = json(&project.properties());
            let fields = properties["fields"].as_array().unwrap().clone();
            let found = fields.into_iter().find(|field| field["key"] == "probe");
            found.map(|field| field["value"].as_str().unwrap().to_owned())
        };
        // By a wire of the net, as the page has it: the properties are
        // the net's, and the probe is set on the net.
        project.go(vec!["u_big".into()]).unwrap();
        project.work.edit(|editor| editor.select("w_next"));
        assert_eq!(json(&project.properties())["title"], "net next");
        assert_eq!(probe(&project).as_deref(), Some("none"));
        assert!(project.set("n_next", "probe", "decimal"));
        assert_eq!(probe(&project).as_deref(), Some("decimal"));
        assert_eq!(
            json(&project.probes()),
            json!([{"probe": json(&project.probes())[0]["probe"], "of": "u_big/n_next", "name": "big.next", "radix": "decimal"}])
        );
        assert_eq!(
            project.selected_probe(),
            json(&project.probes())[0]["probe"]
                .as_str()
                .map(str::to_owned)
        );
        // The module it is inside has no probe of its own, and through
        // the other instance the net has none.
        assert!(!project.file("modules/acc.ron").unwrap().contains("Probe("));
        assert!(
            project
                .file("modules/levels.ron")
                .unwrap()
                .contains("via: [\"u_big\"]")
        );
        assert!(project.file("creda.toml").unwrap().contains("format = 3"));
        project.go(vec!["u_small".into()]).unwrap();
        project.work.edit(|editor| editor.select("w_next"));
        assert_eq!(
            (probe(&project).as_deref(), project.selected_probe()),
            (Some("none"), None)
        );

        // The row, pressed, is where its signal is.
        project.go(Vec::new()).unwrap();
        project.select_signal("u_big/n_next");
        let status = json(&project.status());
        assert_eq!(
            (&status["module"], &status["path"], &status["selection"]),
            (&json!("acc"), &json!(["u_big"]), &json!(["w_next"]))
        );
        // Off by its properties, and the project is format 1 again.
        assert!(project.set("n_next", "probe", "none"));
        assert_eq!(json(&project.probes()), json!([]));
        assert!(project.file("creda.toml").unwrap().contains("format = 1"));
        // At the top it is as it always was.
        project.go(Vec::new()).unwrap();
        assert!(project.set("p_wide", "probe", "hex"));
        assert_eq!(json(&project.probes())[0]["of"], "p_wide");
        assert!(project.file("creda.toml").unwrap().contains("format = 2"));
    }

    #[test]
    fn a_block_is_made_from_the_properties_of_what_is_selected() {
        let mut project = sample();
        let offered = |project: &Project| {
            let properties = json(&project.properties());
            let fields = properties["fields"].as_array().unwrap().clone();
            fields.iter().any(|field| field["key"] == "make-block")
        };
        // Offered when a block is among what is selected, and only then.
        assert!(!offered(&project));
        project.work.edit(|editor| editor.select("w_q"));
        assert!(!offered(&project));
        project.work.edit(|editor| editor.select("u_inc"));
        assert!(offered(&project));
        project.work.edit(|editor| editor.select_also("u_one"));
        assert_eq!(json(&project.properties())["title"], "2 selected");
        assert!(offered(&project));

        assert!(!project.set("", "make-block", "counter"));
        assert_eq!(
            json(&project.status())["message"],
            "there is already a module `counter`"
        );
        assert!(project.set("", "make-block", "incr"));
        let status = json(&project.status());
        assert_eq!(
            (
                &status["instances"],
                status["selection"].as_array().unwrap().len()
            ),
            (&json!(3), 1)
        );
        // One file more, and the counter's own changed.
        assert_eq!(
            project.changed_files(),
            ["modules/counter.ron", "modules/incr.ron"]
        );
        assert!(
            project
                .file("modules/incr.ron")
                .unwrap()
                .contains("made from part of `counter`")
        );
        assert_eq!(json(&project.tree())[0]["of"], "incr");
        project.undo();
        assert!(!project.dirty());
    }

    fn vblock() -> Vec<(String, String)> {
        VBLOCK
            .map(|(path, text)| (path.to_owned(), text.to_owned()))
            .to_vec()
    }

    #[test]
    fn a_verilog_block_is_a_part_of_the_project_and_its_files_are_kept_as_they_are() {
        let files = vblock();
        let mut project = Project::load(&files, 800.0, 600.0, 1).unwrap();
        // Nothing to save: what would be written is what was read,
        // the netlist and the Verilog among it, byte for byte.
        assert!(!project.dirty());
        assert_eq!(
            project.all_files(),
            [
                "creda.toml",
                "modules/vblock.ron",
                "verilog/store.json",
                "verilog/store.v"
            ]
        );
        for (path, text) in &files {
            assert_eq!(project.file(path).as_deref(), Some(text.as_str()), "{path}");
        }
        assert!(project.file("creda.toml").unwrap().contains("format = 3"));
        // It is among the modules, marked, and in the palette to place.
        assert_eq!(
            json(&project.modules()),
            json!([{"name": "store", "top": false, "current": false, "verilog": true}, {"name": "vblock", "top": true, "current": true, "verilog": false}])
        );
        let palette = json(&project.palette());
        let entry = palette
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["tool"] == "store");
        assert_eq!(entry.unwrap()["summary"], "a Verilog block of this project");
        assert_eq!(json(&project.problems()), json!([]));
        // There is no drawing of it to show or to go into, and it is
        // not in the tree of what can be gone into.
        assert_eq!(
            project.show("store").unwrap_err(),
            "`store` is a Verilog block: there is no drawing of it to show; place it from the palette"
        );
        assert_eq!(json(&project.tree()), json!([]));
        project.work.edit(|editor| editor.select("u_a"));
        assert!(project.key("Enter", false, false), "answered, with why not");
        assert_eq!(
            json(&project.status())["message"],
            "`a` is a `store`, a Verilog block: there is nothing drawn inside it to show"
        );
        assert_eq!(
            project.make_top("store").unwrap_err(),
            "`store` is a Verilog block, and the top is a module that is drawn: place it in one"
        );
        // Its pins are the Verilog's ports, in the order declared.
        let properties = json(&project.properties());
        let labels: Vec<&str> = properties["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["label"].as_str().unwrap())
            .collect();
        assert_eq!(
            labels,
            [
                "name",
                "of",
                "note",
                "clk",
                "we",
                "waddr",
                "wdata",
                "raddr",
                "rdata",
                "make a block named"
            ]
        );

        // Renamed, its two files go under the new name, and the
        // module that places it follows.
        project.rename("store", "words").unwrap();
        assert_eq!(
            project.removed_files(),
            ["verilog/store.json", "verilog/store.v"]
        );
        assert_eq!(
            project.changed_files(),
            [
                "modules/vblock.ron",
                "verilog/words.json",
                "verilog/words.v"
            ]
        );
        assert_eq!(
            project.file("verilog/words.json"),
            project.saved.get("verilog/store.json").cloned()
        );
        assert_eq!(json(&project.problems()), json!([]), "still a circuit");
        project.undo();
        assert!(!project.dirty());
    }

    #[test]
    fn a_verilog_block_simulates_as_what_it_is() {
        let mut live = crate::live::Live::open(&vblock(), false, &[]).unwrap();
        live.clock("clk", 10).unwrap();
        // 0x16 into word 1 of both, the second inverted.
        live.set("we", "1").unwrap();
        live.set("waddr", "1").unwrap();
        live.set("wdata", "0x16").unwrap();
        live.cycles(1).unwrap();
        live.set("we", "0").unwrap();
        live.set("raddr", "1").unwrap();
        live.cycles(1).unwrap();
        let state = live.state_json();
        let shown: Vec<&str> = state["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|output| output["text"].as_str().unwrap())
            .collect();
        assert_eq!(shown, ["16", "e9"]);
        // The ports of each block are signals, by the way to them; what
        // is inside one is not.
        live.look("u_b");
        let inside = live.state_json();
        let values = inside["values"].as_object().unwrap();
        assert_eq!(values.len(), 6);
        assert_eq!(values["p_3"], "11101001", "wdata of the second");
        assert_eq!(values["p_5"], "11101001", "and what it gives back");
    }

    #[test]
    fn verilog_changed_after_it_was_imported_is_reported() {
        let mut files = vblock();
        let source = files
            .iter_mut()
            .find(|(path, _)| path == "verilog/store.v")
            .unwrap();
        source.1 = source
            .1
            .replace("rdata <= mem[raddr];", "rdata <= ~mem[raddr];");
        let project = Project::load(&files, 800.0, 600.0, 1).unwrap();
        let problems = json(&project.problems());
        let texts: Vec<&str> = problems
            .as_array()
            .unwrap()
            .iter()
            .map(|problem| problem["text"].as_str().unwrap())
            .collect();
        assert_eq!(
            texts,
            [
                "verilog/store.v is not the Verilog that verilog/store.json was made from: import it again with `creda import`"
            ]
        );
        // Without its Verilog a block still simulates, and that is
        // said too; and a netlist that is not one is refused.
        let without: Vec<(String, String)> = vblock()
            .into_iter()
            .filter(|(path, _)| path != "verilog/store.v")
            .collect();
        let project = Project::load(&without, 800.0, 600.0, 1).unwrap();
        assert_eq!(json(&project.problems()).as_array().unwrap().len(), 1);
        assert_eq!(project.all_files().len(), 3);
        let mut broken = vblock();
        broken
            .iter_mut()
            .find(|(path, _)| path == "verilog/store.json")
            .unwrap()
            .1 = "{}".into();
        let error = Project::load(&broken, 800.0, 600.0, 1).err().unwrap();
        assert!(error.starts_with("verilog/store.json: "), "{error}");
    }

    #[test]
    fn a_module_is_renamed_from_its_properties() {
        let mut project = sample();
        project.add("pair").unwrap();
        project.set_tool("counter");
        project.pointer_down(100.0, 100.0, 0, false, false);
        project.pointer_up(100.0, 100.0);
        project.key("Escape", false, false);
        project.show("counter").unwrap();
        project.mark_saved();

        // With nothing selected, the module's own name is the first
        // of its properties.
        let properties = json(&project.properties());
        assert_eq!(properties["title"], "module counter");
        assert_eq!(
            properties["fields"][0],
            json!({"key": "module-name", "label": "name", "value": "counter", "hint": "", "choices": [], "fixed": false})
        );
        assert!(project.set("", "module-name", "count8"));
        assert_eq!(json(&project.properties())["title"], "module count8");
        assert_eq!(json(&project.status())["module"], "count8");
        assert_eq!(project.top(), "count8");
        // Its file goes and another comes; the module that holds one
        // and the project's own file change.
        assert_eq!(project.removed_files(), ["modules/counter.ron"]);
        assert_eq!(
            project.changed_files(),
            ["creda.toml", "modules/count8.ron", "modules/pair.ron"]
        );
        assert!(
            project
                .file("modules/pair.ron")
                .unwrap()
                .contains("of: \"count8\"")
        );

        // A name that is taken is refused, and the page is told why.
        assert!(!project.set("", "module-name", "pair"));
        assert_eq!(
            json(&project.status())["message"],
            "there is already a module `pair`"
        );
        // One undo, by the key, and no file differs from what is kept.
        project.key("z", true, false);
        assert_eq!(json(&project.status())["module"], "counter");
        assert!(!project.dirty());
    }

    #[test]
    fn a_project_goes_through_a_zip_unchanged() {
        let mut project = Project::blank("my first: design", 640.0, 400.0, 7).unwrap();
        assert_eq!(project.folder(), "my_first__design");
        assert!(!project.dirty(), "nothing drawn, nothing to lose");
        project.add("child").unwrap();
        project.set_tool("port:in");
        project.pointer_down(100.0, 100.0, 0, false, false);
        project.pointer_up(100.0, 100.0);
        project.show("main").unwrap();
        project.set_tool("child");
        project.pointer_down(200.0, 100.0, 0, false, false);
        project.pointer_up(200.0, 100.0);
        let files = project.files();
        assert_eq!(files.len(), 3);

        let zip = project.zip();
        let unpacked = crate::zip::unpack(&zip).unwrap();
        assert_eq!(unpacked[0].0, "my_first__design/creda.toml");
        let again = Project::unzip(&zip, 640.0, 400.0, 9).unwrap();
        assert_eq!(again.files(), files);
        assert_eq!(again.name(), "my first: design");
        assert!(!again.dirty(), "what was read is what would be written");
        assert_eq!(again.zip(), zip);

        let mut again = again;
        again.set_name("  ");
        again.set_name(" second ");
        assert_eq!(again.changed_files(), ["creda.toml"]);
        assert_eq!(again.all_files().len(), 3);
        assert_eq!(again.folder(), "second");

        // One made by rule opens with nothing to save and nothing wrong.
        let made = Project::grid(6, 4, 640.0, 400.0, 1.0);
        assert!(!made.dirty());
        assert_eq!(made.problems(), "[]");
        assert_eq!(made.editor().module().instances.len(), 24);

        assert_eq!(
            Project::unzip(b"PK nothing", 640.0, 400.0, 1)
                .err()
                .unwrap(),
            "this is not a zip file"
        );
        assert_eq!(
            Project::blank("  ", 640.0, 400.0, 1).err().unwrap(),
            "a project needs a name"
        );
    }

    #[test]
    fn verilog_is_imported_as_a_block_without_yosys() {
        let store = include_str!("../../../tests/designs/vblock/store.v");
        let mut project = sample();
        let said = project
            .import("store.v", store, None, None, None, &[])
            .unwrap();
        assert!(
            said.starts_with("imported `store` as the block `store`"),
            "{said}"
        );
        assert!(
            said.contains("ports clk[1] we[1] waddr[2] wdata[4] raddr[2] rdata[4]"),
            "{said}"
        );
        let netlist = project.file("verilog/store.json").unwrap();
        assert!(netlist.contains("\"creator\": \"CReda\""));
        assert!(netlist.contains("\"$mem_v2\""));
        assert_eq!(project.file("verilog/store.v").unwrap(), store);
        // A project with a Verilog block is format 3.
        assert!(project.file("creda.toml").unwrap().contains("format = 3"));
        assert!(
            project.modules().contains("\"store\""),
            "{}",
            project.modules()
        );
        assert!(project.palette().contains("store"));
        assert!(project.dirty());
        // As the command line keeps it: not stale when read again.
        let files: Vec<(String, String)> = project.files().into_iter().collect();
        let reread = Project::load(&files, 640.0, 400.0, 1).unwrap();
        assert!(reread.notes.is_empty(), "{:?}", reread.notes);

        // Again, as another name, and the first replaced by its own again.
        let said = project
            .import("store.v", store, Some("store"), Some("memory"), None, &[])
            .unwrap();
        assert!(said.contains("as the block `memory`"), "{said}");
        project
            .import("store.v", store, None, None, None, &[])
            .unwrap();

        // Refused, each with why, and nothing changed.
        let files = project.files();
        let refusals = [
            (
                project.import(
                    "broken.v",
                    "module m (input a);\n  assign = a;\nendmodule\n",
                    None,
                    None,
                    None,
                    &[],
                ),
                "broken.v:2:10: expected",
            ),
            (
                project.import("store.v", store, None, Some("counter"), None, &[]),
                "the project has a module `counter` drawn already",
            ),
            (
                project.import("store.v", store, None, Some("add"), None, &[]),
                "`add` is a block of the library",
            ),
            (
                project.import("store.v", store, Some("nope"), None, None, &[]),
                "there is no module `nope`",
            ),
            (
                project.import(
                    "p.v",
                    "module p (input c);\n  always @(posedge c) $display(\"x\");\nendmodule\n",
                    None,
                    None,
                    None,
                    &[],
                ),
                "`$display` in a design prints",
            ),
        ];
        for (result, reason) in refusals {
            let error = result.unwrap_err();
            assert!(error.contains(reason), "{error}, not {reason}");
        }
        assert_eq!(project.files(), files);

        // Over a block imported with Yosys, and undone: as it was.
        let mut kept =
            Project::kept("vblock", 640.0, 400.0, 1.0).unwrap_or_else(|_| panic!("kept"));
        let before = kept.files();
        let wide = store.replace("parameter W = 4", "parameter W = 8");
        let revision = |project: &Project| json(&project.status())["revision"].as_u64().unwrap();
        let first = revision(&kept);
        kept.import("store.v", &wide, None, None, None, &[])
            .unwrap();
        assert_ne!(kept.files(), before);
        // A block put in where one was: the revision still goes up, and
        // again when it is undone, so the page looks again.
        let second = revision(&kept);
        assert!(second > first, "{first} then {second}");
        kept.undo();
        assert!(revision(&kept) > second);
        let after = kept.files();
        for (path, text) in &before {
            assert_eq!(after.get(path), Some(text), "{path}");
        }
        assert_eq!(after.len(), before.len());
        assert!(!kept.dirty(), "{:?}", kept.unsaved());

        // Undone, gone.
        project.undo();
        project.undo();
        project.undo();
        assert!(project.file("verilog/store.json").is_none());
        assert!(project.file("verilog/memory.json").is_none());
    }

    #[test]
    fn testbenches_are_kept_checked_and_started_from() {
        let mut project = sample();
        assert!(project.testbenches().is_empty());
        // One to start from: the counter's inputs driven, its clock and
        // reset known by their names; it reads, and can be played.
        let start = project.new_testbench().unwrap();
        assert!(start.contains("  always #5 clk = ~clk;\n"), "{start}");
        assert!(
            start.contains("  counter dut (.clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap));\n"),
            "{start}"
        );
        assert!(start.contains("    #20 rst = 0;\n"), "{start}");
        assert_eq!(project.check_testbench("testbench.v", &start), "[]");
        // What is wrong, with where.
        let wrong = start.replace("#20 rst = 0;", "#20 rest = 0;");
        let said: Value =
            serde_json::from_str(&project.check_testbench("testbench.v", &wrong)).unwrap();
        let line = wrong
            .lines()
            .position(|line| line.contains("rest = 0"))
            .unwrap()
            + 1;
        assert_eq!(
            said,
            json!([{"line": line, "column": 9, "message": "there is no variable `rest`"}])
        );
        // Kept with the project's files, and opened again with them.
        assert!(start.contains("  reg rst = 1;\n"), "{start}");
        for bad in ["../x.v", "x.txt", ".v", "a/b.v"] {
            assert_eq!(
                project.keep_testbench(bad, "").unwrap_err(),
                format!("`{bad}` is not a testbench's name: a name ending in .v or .sv")
            );
        }
        project.keep_testbench("testbench.v", &start).unwrap();
        assert_eq!(project.testbenches(), ["testbench.v"]);
        let files = project.files();
        assert_eq!(files["testbench/testbench.v"], start);
        assert_eq!(project.unsaved().0, ["testbench/testbench.v"]);
        let listed: Vec<(String, String)> = files.into_iter().collect();
        let again = Project::load(&listed, 800.0, 600.0, 1).unwrap();
        assert_eq!(again.testbench("testbench.v"), start);
        assert!(again.unsaved().0.is_empty());
        project.remove_testbench("testbench.v");
        assert!(
            project
                .files()
                .keys()
                .all(|path| !path.starts_with("testbench/"))
        );
        // Formatted: the one layout, as written already.
        assert_eq!(
            Project::format_verilog("testbench.v", &start).unwrap(),
            start
        );
    }

    #[test]
    fn an_input_is_found_on_the_screen() {
        let project = sample();
        let at = project.input_at("en");
        assert_eq!(at.len(), 2);
        // Where its place is, through the view.
        let editor = project.top_editor();
        let port = editor
            .module()
            .ports
            .iter()
            .find(|port| port.name == "en")
            .unwrap();
        let place = editor
            .module()
            .geometry
            .places
            .iter()
            .find(|place| place.of == port.id)
            .unwrap();
        let (x, y) = editor
            .view()
            .to_screen((f64::from(place.x), f64::from(place.y)));
        assert_eq!(at, [x, y]);
        assert!(project.input_at("nope").is_empty());
    }
}
