//! Project folders: reading them, checking them, and rewriting them in
//! the form creda writes.

use creda_sim::PowerUp;
use std::fs;
use std::path::{Path, PathBuf};

use creda_core::elab::elaborate;
use creda_core::netlist::Netlist;
use creda_schem::file::{self, has_comments, read_project_with, write_module, write_project_file};
use creda_schem::{Project, lower};
use creda_sim::Kernel;
use creda_wave::vcd::Vcd;

/// The text of `creda.toml`, and of each file in `modules/` with its
/// name, in name order.
struct Files {
    project: String,
    modules: Vec<(String, String)>,
    /// The Verilog blocks: for each, its name, its Verilog, and the
    /// netlist made of it, from `verilog/`.
    verilog: Vec<(String, String, String)>,
    /// The contents of memories, from `memory/`: each file's name and
    /// its text.
    memory: Vec<(String, String)>,
}

fn read_files(dir: &Path) -> Result<Files, String> {
    let read =
        |path: PathBuf| fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()));
    let project = read(dir.join("creda.toml"))?;
    let modules_dir = dir.join("modules");
    let entries =
        fs::read_dir(&modules_dir).map_err(|e| format!("{}: {e}", modules_dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".ron"))
        .collect();
    names.sort();
    let modules = names
        .into_iter()
        .map(|name| Ok((name.clone(), read(modules_dir.join(&name))?)))
        .collect::<Result<_, String>>()?;
    // A Verilog block is a netlist in `verilog/`, with the Verilog it
    // was made from beside it.
    let verilog_dir = dir.join("verilog");
    let mut blocks: Vec<String> = match fs::read_dir(&verilog_dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|name| Some(name.strip_suffix(".json")?.to_owned()))
            .collect(),
        Err(_) => Vec::new(),
    };
    blocks.sort();
    let verilog = blocks
        .into_iter()
        .map(|name| {
            let netlist = read(verilog_dir.join(format!("{name}.json")))?;
            // Without its Verilog it still simulates; `check` says so.
            let source = fs::read_to_string(verilog_dir.join(format!("{name}.v")));
            Ok((name, source.unwrap_or_default(), netlist))
        })
        .collect::<Result<_, String>>()?;
    let memory_dir = dir.join("memory");
    let mut kept: Vec<String> = match fs::read_dir(&memory_dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.ends_with(".hex"))
            .collect(),
        Err(_) => Vec::new(),
    };
    kept.sort();
    let memory = kept
        .into_iter()
        .map(|name| Ok((name.clone(), read(memory_dir.join(&name))?)))
        .collect::<Result<_, String>>()?;
    Ok(Files {
        project,
        modules,
        verilog,
        memory,
    })
}

fn read(dir: &Path) -> Result<(Files, Project), String> {
    let files = read_files(dir)?;
    let mut project = read_project_with(&files.project, &files.modules, &files.verilog)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    file::read_memories(&mut project, &files.memory)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok((files, project))
}

/// The netlist of a project, from its top module or from `top`.
pub fn netlist(dir: &Path, top: Option<&str>) -> Result<Netlist, String> {
    let (_, mut project) = read(dir)?;
    if let Some(top) = top {
        project.top = top.to_owned();
    }
    let design = lower(&project).map_err(|e| format!("{}: {e}", dir.display()))?;
    elaborate(&design).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Plays a bench file on a project, and writes the waveforms if asked.
pub fn play(dir: &Path, bench: &Path, vcd: Option<&Path>) -> Result<(), String> {
    let (_, project) = read(dir)?;
    let at = |error: String| format!("{}: {error}", bench.display());
    let text = fs::read_to_string(bench).map_err(|error| at(error.to_string()))?;
    let bench = creda_live::bench::read(&text).map_err(at)?;
    let session = match vcd {
        Some(path) => {
            let named = |error: std::io::Error| format!("{}: {error}", path.display());
            let file = fs::File::create(path).map_err(named)?;
            creda_live::vcd::play(&project, &bench, std::io::BufWriter::new(file)).map_err(at)?
        }
        None => creda_live::Session::replay(&project, &bench, &mut |_| {}).map_err(at)?,
    };
    println!(
        "played {} steps on `{}` to time {}",
        bench.steps.len(),
        project.top,
        session.time()
    );
    for (number, signal) in session.signals().iter().enumerate() {
        println!("  {} = {}", signal.name, session.value(number));
    }
    Ok(())
}

/// Writes a project's drawing as Verilog, to `out` or standard output.
pub fn verilog(dir: &Path, out: Option<&Path>) -> Result<(), String> {
    let (_, project) = read(dir)?;
    let text = creda_schem::hdl::write(&project)?;
    match out {
        Some(path) => fs::write(path, text).map_err(|error| format!("{}: {error}", path.display())),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

/// Plays a testbench in Verilog on a project: prints what it prints, and
/// what failed; writes the VCD its `$dumpfile` names (or `vcd`).
pub fn play_testbench(
    dir: &Path,
    bench: &Path,
    vcd: Option<&Path>,
    plusargs: Vec<String>,
    limit: u64,
) -> Result<(), String> {
    let (_, project) = read(dir)?;
    let text =
        fs::read_to_string(bench).map_err(|error| format!("{}: {error}", bench.display()))?;
    let zero = fs::read_to_string(dir.join("creda.toml"))
        .ok()
        .and_then(|text| file::read_project_file(&text).ok())
        .is_some_and(|file| file.power_up.as_deref() == Some("zero"));
    let options = creda_live::testbench::Options {
        power_up: if zero {
            creda_sim::PowerUp::Zero
        } else {
            creda_sim::PowerUp::X
        },
        limit,
        plusargs,
        ..creda_live::testbench::Options::default()
    };
    let name = bench.display().to_string();
    let run = creda_live::testbench::play(&project, &name, &text, &options)
        .map_err(|problems| problems.join("\n"))?;
    print!("{}", run.log());
    let path = vcd
        .map(Path::to_path_buf)
        .or_else(|| run.dumpfile.as_ref().map(std::path::PathBuf::from));
    if let Some(path) = path {
        let named = |error: std::io::Error| format!("{}: {error}", path.display());
        let file = fs::File::create(&path).map_err(named)?;
        creda_live::vcd::export(&run.session, &project.top, std::io::BufWriter::new(file))
            .map_err(named)?;
    }
    let mut said = Vec::new();
    for failure in &run.failures {
        let place = if failure.line > 0 {
            format!("{name}:{}: ", failure.line)
        } else {
            format!("{name}: ")
        };
        said.push(format!(
            "{place}at time {}: {}",
            failure.time, failure.message
        ));
    }
    if !run.finished && run.failures.is_empty() {
        said.push(format!(
            "{name}: ended at time {} with nothing more to do, before `$finish`",
            run.session.time()
        ));
    }
    if said.is_empty() {
        eprintln!(
            "{name}: passed, to `$finish` at time {}",
            run.session.time()
        );
        Ok(())
    } else {
        Err(said.join("\n"))
    }
}

/// Compares the ports of a project's top module in a VCD file with a
/// reference; with `inside`, also every port and net of every instance
/// below the top that the reference names by the same path.
pub fn same(
    dir: &Path,
    vcd: &Path,
    reference: &Path,
    scope: &str,
    inside: bool,
) -> Result<(), String> {
    let (_, project) = read(dir)?;
    let top = project
        .modules
        .get(&project.top)
        .ok_or_else(|| format!("there is no module `{}`", project.top))?;
    let mut names: Vec<String> = top.ports.iter().map(|port| port.name.clone()).collect();
    let parsed = |path: &Path| -> Result<Vcd, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Vcd::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    };
    let (ours, theirs) = (parsed(vcd)?, parsed(reference)?);
    let ports = names.len();
    if inside {
        // Every name a session of the project has, by its path, that
        // the reference has too. The top's ports are held to above.
        let session = creda_live::Session::new(&project, creda_sim::PowerUp::X)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        for signal in session.signals() {
            let known = theirs.code(&format!("{scope}.{}", signal.name)).is_some();
            if known && !names.contains(&signal.name) {
                names.push(signal.name.clone());
            }
        }
    }
    let same = creda_wave::same::compare(&ours, &project.top, &theirs, scope, &names)?;
    match same.difference {
        Some(difference) => Err(format!(
            "{} differs from the reference after {} instants: {difference}",
            vcd.display(),
            same.instants
        )),
        None => {
            let more = match same.signals - ports {
                0 => String::new(),
                more => format!(" and {more} signals inside"),
            };
            println!(
                "same: {ports} ports{more} at {} instants, to time {} {}",
                same.instants, same.last_time, theirs.timescale
            );
            Ok(())
        }
    }
}

/// The passes that make a netlist the simulator runs: the pinned
/// script every test design goes through.
const PASSES: &str = include_str!("../../../scripts/elab.ys");

/// What may name a Verilog block: what may name a module.
fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Brings Verilog into a project as a block: runs Yosys on the sources
/// with the pinned passes, and writes into the project's `verilog/`
/// the Verilog as given and the netlist made of it. Nothing is written
/// unless the result is something the simulator runs.
pub fn import(
    dir: &Path,
    sources: &[PathBuf],
    top: Option<&str>,
    params: &[String],
    name: Option<&str>,
    creda: bool,
) -> Result<(), String> {
    let (files, project) = read(dir)?;
    // The Verilog, as given: several files one after another.
    let mut source = String::new();
    for path in sources {
        let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        source.push_str(&text);
        if !text.ends_with('\n') {
            source.push('\n');
        }
    }
    if sources.is_empty() {
        return Err("give the Verilog to import".into());
    }

    // Yosys reads it under the name it will be kept by, in a folder of
    // its own, so that what the netlist says of where things came from
    // is the file in the project and not wherever it was imported from.
    let given = sources[0].file_stem().and_then(|stem| stem.to_str());
    let stem = name.or(top).or(given).unwrap_or("block");
    let work = std::env::temp_dir().join(format!("creda-import-{}", std::process::id()));
    let made_here = || -> Result<String, String> {
        // Made by CReda: a file the design reads is beside its source.
        let mut pairs = Vec::new();
        for param in params {
            let (key, value) = param.split_once('=').ok_or_else(|| {
                format!("`{param}` is not a parameter and a value: write NAME=value")
            })?;
            top.ok_or("to give a parameter a value, name the module with --top")?;
            pairs.push((key.to_owned(), value.to_owned()));
        }
        let beside = sources[0]
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let reader = |file: &str| fs::read_to_string(beside.join(file)).ok();
        let design = creda_synth::synthesize_with(
            &[(format!("{stem}.v"), source.clone())],
            top,
            &pairs,
            &reader,
        )
        .map_err(|problems| format!("CReda refused it:\n{}", problems.join("\n")))?;
        Ok(creda_hdl::yosys_json::write(&design, "CReda"))
    };
    let done = if creda {
        made_here()
    } else {
        (|| {
            fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
            fs::write(work.join(format!("{stem}.v")), &source).map_err(|e| e.to_string())?;
            let mut script = format!("read_verilog {stem}.v; ");
            let top_flag = match top {
                Some(top) => format!("-top {top}"),
                None => "-auto-top".to_owned(),
            };
            for param in params {
                let (key, value) = param.split_once('=').ok_or_else(|| {
                    format!("`{param}` is not a parameter and a value: write NAME=value")
                })?;
                let module =
                    top.ok_or("to give a parameter a value, name the module with --top")?;
                script.push_str(&format!("chparam -set {key} {value} {module}; "));
            }
            script.push_str(&format!("hierarchy -check {top_flag}; "));
            for pass in PASSES
                .lines()
                .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            {
                script.push_str(&format!("{pass}; "));
            }
            script.push_str("write_json out.json");
            let ran = std::process::Command::new("yosys")
                .args(["-q", "-p", &script])
                .current_dir(&work)
                .output()
                .map_err(|e| format!("cannot run yosys: {e}"))?;
            if !ran.status.success() {
                // In Yosys's own words: the last lines it wrote.
                let said = String::from_utf8_lossy(&ran.stderr);
                let said: Vec<&str> = said
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .collect();
                let from = said.len().saturating_sub(6);
                return Err(format!("Yosys refused it:\n{}", said[from..].join("\n")));
            }
            fs::read_to_string(work.join("out.json")).map_err(|e| e.to_string())
        })()
    };
    let _ = fs::remove_dir_all(&work);
    let written = done?;

    // What it is called: as asked, or as the Verilog's top module is.
    let design = creda_hdl::yosys_json::read(&written, None).map_err(|e| e.to_string())?;
    let top_name = design.modules[design.top].name.clone();
    let block = name.unwrap_or(&top_name).to_owned();
    if !is_name(&block) {
        return Err(format!(
            "`{block}` cannot name a block: letters, digits and `_`, not starting with a digit; name it with --as"
        ));
    }
    if creda_schem::library::block(&block).is_some() {
        return Err(format!(
            "`{block}` is a block of the library; name it with --as"
        ));
    }
    if project
        .modules
        .get(&block)
        .is_some_and(|module| module.verilog.is_none())
    {
        return Err(format!(
            "the project has a module `{block}` drawn already; name it with --as"
        ));
    }
    // Something the simulator runs, or nothing is written.
    let netlist = elaborate(&design).map_err(|e| format!("`{top_name}`: {e}"))?;
    for cell in &netlist.cells {
        Kernel::for_cell(&netlist, cell).map_err(|e| format!("cell `{}`: {e}", cell.name))?;
    }

    // The netlist as Yosys wrote it, with a note of what it was made
    // from put in beside Yosys's own.
    let note = format!(
        "{{\n  \"creda\": {{\n    \"source\": \"{}\",\n    \"top\": \"{top_name}\",\n    \"params\": \"{}\"\n  }},",
        creda_schem::verilog::mark(&source),
        params.join(" ")
    );
    let Some(rest) = written.strip_prefix('{') else {
        return Err("Yosys did not write a netlist".into());
    };
    let netlist_text = format!("{note}{rest}");
    creda_schem::verilog::read(&block, &source, &netlist_text)?;

    let verilog_dir = dir.join("verilog");
    fs::create_dir_all(&verilog_dir).map_err(|e| format!("{}: {e}", verilog_dir.display()))?;
    let write = |file: String, text: &str| {
        let path = verilog_dir.join(file);
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    };
    write(format!("{block}.v"), &source)?;
    write(format!("{block}.json"), &netlist_text)?;
    // A project with a Verilog block is format 3.
    let mut project_file =
        file::read_project_file(&files.project).map_err(|e| format!("creda.toml: {e}"))?;
    project_file.format = project_file.format.max(3);
    let path = dir.join("creda.toml");
    fs::write(&path, write_project_file(&project_file))
        .map_err(|e| format!("{}: {e}", path.display()))?;

    let ports: Vec<String> = design.modules[design.top]
        .ports
        .iter()
        .map(|port| format!("{}[{}]", port.name, port.bits.len()))
        .collect();
    println!(
        "imported `{top_name}` as the block `{block}`: {} cells, ports {}",
        netlist.cells.len(),
        ports.join(" ")
    );
    println!("  verilog/{block}.v     the Verilog, as given");
    println!(
        "  verilog/{block}.json  the netlist {} made of it",
        if creda { "CReda" } else { "Yosys" }
    );
    Ok(())
}

pub fn check(dir: &Path) -> Result<(), String> {
    let (files, project) = read(dir)?;
    let mut problems = 0;
    for module in project.modules.values() {
        for problem in module.problems() {
            eprintln!("creda: module `{}`: {problem}", module.name);
            problems += 1;
        }
        // The drawing may not show a connection the netlist lacks.
        for problem in creda_schem::geometry::disagreements(module, &project) {
            eprintln!("creda: module `{}`: {problem}", module.name);
            problems += 1;
        }
    }
    // A Verilog block's netlist must be of the Verilog kept with it.
    for module in project.modules.values() {
        if module
            .verilog
            .as_ref()
            .is_some_and(|imported| imported.stale())
        {
            eprintln!(
                "creda: verilog/{0}.v is not the Verilog that verilog/{0}.json was made from: import it again",
                module.name
            );
            problems += 1;
        }
    }
    // A probe inside an instance is kept in the top module, and what it
    // is on may have gone from under it.
    if let Some(top) = project.modules.get(&project.top) {
        for probe in top.probes.iter().filter(|probe| !probe.is_own()) {
            if project.signal_name(&probe.via, &probe.of).is_none() {
                eprintln!(
                    "creda: module `{}`: probe `{}` is on `{}`, which is not there",
                    top.name,
                    probe.id,
                    probe.key()
                );
                problems += 1;
            }
        }
    }
    // Not an error, but a save would lose them.
    for (name, text) in &files.modules {
        if has_comments(text) {
            println!(
                "note: modules/{name} has comments, which a save does not keep; use a `note` instead"
            );
        }
    }
    if problems > 0 {
        return Err(format!("{}: {problems} problems", dir.display()));
    }

    let design = lower(&project).map_err(|e| format!("{}: {e}", dir.display()))?;
    let netlist = elaborate(&design).map_err(|e| format!("{}: {e}", dir.display()))?;
    for cell in &netlist.cells {
        Kernel::for_cell(&netlist, cell)
            .map_err(|e| format!("{}: cell `{}`: {e}", dir.display(), cell.name))?;
    }
    let instances: usize = project
        .modules
        .values()
        .map(|module| module.instances.len())
        .sum();
    println!(
        "ok: project `{}`, top `{}`: {} modules with {instances} instances, {} cells to simulate",
        project.name,
        project.top,
        project.modules.len(),
        netlist.cells.len()
    );
    if netlist.undriven_bits > 0 {
        println!(
            "note: {} bits are read that nothing drives",
            netlist.undriven_bits
        );
    }
    if netlist.multi_driven_bits > 0 {
        println!(
            "note: {} bits have more than one driver",
            netlist.multi_driven_bits
        );
    }
    Ok(())
}

pub fn fmt(dir: &Path, check: bool) -> Result<(), String> {
    let (files, project) = read(dir)?;
    let mut project_file =
        file::read_project_file(&files.project).map_err(|e| format!("creda.toml: {e}"))?;
    // The lowest format that holds what the project has.
    project_file.format = file::format_of(project.modules.values());
    // How it powers up is format 5.
    if project_file.power_up.is_some() {
        project_file.format = project_file.format.max(5);
    }
    let mut wanted = vec![(
        "creda.toml".to_owned(),
        files.project.clone(),
        write_project_file(&project_file),
    )];
    for (name, text) in &files.modules {
        let module = &project.modules[name.trim_end_matches(".ron")];
        wanted.push((
            format!("modules/{name}"),
            text.clone(),
            write_module(module),
        ));
    }
    let stale: Vec<&(String, String, String)> = wanted
        .iter()
        .filter(|(_, now, canonical)| now != canonical)
        .collect();
    if check {
        return match stale.is_empty() {
            true => Ok(()),
            false => {
                let names: Vec<&str> = stale.iter().map(|(name, _, _)| name.as_str()).collect();
                Err(format!(
                    "{}: not as creda writes them: {}",
                    dir.display(),
                    names.join(", ")
                ))
            }
        };
    }
    for (name, _, canonical) in &stale {
        let path = dir.join(name);
        fs::write(&path, canonical).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("rewrote {}", path.display());
    }
    Ok(())
}

/// Draws every module of the project that has no drawing, and writes
/// it back.
pub fn lay_out(dir: &Path, again: &[String]) -> Result<(), String> {
    let (_, project) = read(dir)?;
    if let Some(name) = again
        .iter()
        .find(|name| !project.modules.contains_key(*name))
    {
        return Err(format!("there is no module `{name}` to draw again"));
    }
    let mut drawn = 0;
    for (name, module) in &project.modules {
        let empty = module.geometry.places.is_empty() && module.geometry.wires.is_empty();
        // A Verilog block and a state machine are not drawings of blocks.
        if !(empty || again.contains(name)) || module.verilog.is_some() || module.fsm.is_some() {
            continue;
        }
        let mut module = module.clone();
        creda_schem::layout::lay_out(&mut module, &project).map_err(|e| format!("{name}: {e}"))?;
        let path = dir.join("modules").join(format!("{name}.ron"));
        fs::write(&path, write_module(&module)).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("drew {}", path.display());
        drawn += 1;
    }
    println!("{drawn} modules drawn");
    Ok(())
}

/// What `creda run` is asked: clocks and inputs to give the top, a reset
/// to hold first, how many cycles at most, breakpoints and signals to
/// show at the end.
pub struct Run {
    /// `NAME=PERIOD`.
    pub clocks: Vec<String>,
    /// `NAME=VALUE`.
    pub set: Vec<String>,
    /// `NAME`, `NAME=CYCLES`, or with `!` before it for one active low.
    pub reset: Option<String>,
    pub cycles: u64,
    /// `SIGNAL CONDITION`, as `cpu.pc == 0x100` or `done rises`.
    pub breaks: Vec<String>,
    pub watch: Vec<String>,
    pub zero: bool,
}

/// Runs a project's top module by hand: its clocks and inputs given,
/// a reset held, then cycles until a breakpoint comes true or there have
/// been as many as asked; says where it stopped and what the signals
/// watched are.
pub fn run(dir: &Path, asked: &Run) -> Result<(), String> {
    use creda_live::breaks::{Breakpoints, hex};
    let (_, project) = read(dir)?;
    let power_up = if asked.zero {
        PowerUp::Zero
    } else {
        PowerUp::X
    };
    let mut session = creda_live::Session::new(&project, power_up)?;
    let pair = |text: &str, what: &str| {
        text.split_once('=')
            .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
            .ok_or_else(|| format!("`{text}`: write it as NAME={what}"))
    };
    for clock in &asked.clocks {
        let (name, period) = pair(clock, "PERIOD")?;
        let period: u64 = period
            .parse()
            .map_err(|_| format!("`{clock}`: the period is a whole number of time units"))?;
        session.set_clock(&name, period)?;
    }
    for setting in &asked.set {
        let (name, value) = pair(setting, "VALUE")?;
        session.set_text(&name, &value)?;
    }
    let period = session
        .cycle()
        .ok_or("no input is a clock: give one with --clock NAME=PERIOD")?;
    if let Some(reset) = &asked.reset {
        let (low, reset) = match reset.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, reset.as_str()),
        };
        let (name, cycles) = match reset.split_once('=') {
            Some((name, cycles)) => (
                name.trim(),
                cycles
                    .trim()
                    .parse::<u64>()
                    .map_err(|_| format!("`{reset}`: cycles is a whole number"))?,
            ),
            None => (reset.trim(), 2),
        };
        let (on, off) = if low { ("0", "1") } else { ("1", "0") };
        session.set_text(name, on)?;
        session.wait(period * cycles)?;
        session.set_text(name, off)?;
        println!("reset: {name} held at {on} for {cycles} cycles, then {off}");
    }
    let mut breaks = Breakpoints::default();
    for spec in &asked.breaks {
        let spec = spec.trim();
        let (signal, condition) = spec.split_once(char::is_whitespace).ok_or_else(|| {
            format!("`{spec}`: write a breakpoint as SIGNAL CONDITION, as `cpu.pc == 0x100`")
        })?;
        breaks.add(&session, signal, condition)?;
    }
    breaks.prime(&session);
    let started = session.time();
    let mut ran = 0;
    let mut hit = None;
    while ran < asked.cycles {
        session.wait(period)?;
        ran += 1;
        if let Some(found) = breaks.check(&session) {
            hit = Some(found);
            break;
        }
    }
    match &hit {
        Some(hit) => println!(
            "ran {ran} cycles, time {started} to {}: stopped at breakpoint {}, {} {} ({} = {})",
            session.time(),
            hit.id,
            hit.signal,
            hit.condition,
            hit.signal,
            hex(&hit.value)
        ),
        None => println!(
            "ran {ran} cycles, time {started} to {}{}",
            session.time(),
            if breaks.any() {
                "; no breakpoint came true"
            } else {
                ""
            }
        ),
    }
    let watched: Vec<String> = if asked.watch.is_empty() {
        // The top module's own ports, as `play` shows them.
        session
            .signals()
            .iter()
            .filter(|signal| signal.path.is_empty())
            .map(|signal| signal.name.clone())
            .collect()
    } else {
        asked.watch.clone()
    };
    for name in &watched {
        match session.value_of(name) {
            Some(value) => println!("  {name} = {} (hex {})", value, hex(&value)),
            None => println!("  {name}: no such signal"),
        }
    }
    Ok(())
}

/// The Verilog files given, and those a file list names: one a line,
/// `//` for a comment, a line's place taken from the list's folder.
pub fn listed(sources: &[PathBuf], filelist: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let mut all = sources.to_vec();
    if let Some(list) = filelist {
        let text = fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
        let folder = list.parent().map(Path::to_path_buf).unwrap_or_default();
        for line in text.lines() {
            let line = line.split("//").next().unwrap_or("").trim();
            if !line.is_empty() {
                all.push(folder.join(line));
            }
        }
    }
    Ok(all)
}

/// The passes before a design is drawn: its processes made cells, those
/// cells as few and as narrow as they can be, a case of many values a
/// tree of `$mux`es, and its memories one cell each. Its modules stay
/// apart.
const DRAW_PASSES: &str = "proc; opt; wreduce; pmuxtree; opt_clean; memory -nomap; opt_clean; setundef -zero; autoname";

/// Brings a design in as a new project that keeps its hierarchy: each
/// module a drawing, its own logic cells of the library, and what cannot
/// be drawn Verilog blocks. Then draws, and checks, the project.
pub fn import_hierarchy(
    dir: &Path,
    sources: &[PathBuf],
    top: &str,
    params: &[String],
    keep: &[String],
) -> Result<(), String> {
    if dir.join("creda.toml").exists() {
        return Err(format!(
            "{} is a project already: --hierarchy makes a new one",
            dir.display()
        ));
    }
    if sources.is_empty() {
        return Err("give the Verilog to import".into());
    }
    // Which file defines each module, for the blocks.
    let mut defines: std::collections::BTreeMap<String, PathBuf> = Default::default();
    let mut absolute = Vec::new();
    for path in sources {
        let path = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for line in text.lines() {
            let mut words = line.split_whitespace();
            if words.next() == Some("module")
                && let Some(word) = words.next()
            {
                let name: String = word
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
                    .collect();
                defines.entry(name).or_insert_with(|| path.clone());
            }
        }
        absolute.push(path);
    }

    let work = std::env::temp_dir().join(format!("creda-hierarchy-{}", std::process::id()));
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let ran = (|| {
        let mut script = String::new();
        for path in &absolute {
            script.push_str(&format!("read_verilog \"{}\"; ", path.display()));
        }
        for param in params {
            let (key, value) = param.split_once('=').ok_or_else(|| {
                format!("`{param}` is not a parameter and a value: write NAME=value")
            })?;
            script.push_str(&format!("chparam -set {key} {value} {top}; "));
        }
        script.push_str(&format!(
            "hierarchy -check -top {top}; {DRAW_PASSES}; write_json out.json"
        ));
        let ran = std::process::Command::new("yosys")
            .args(["-q", "-p", &script])
            .current_dir(&work)
            .output()
            .map_err(|e| format!("cannot run yosys: {e}"))?;
        if !ran.status.success() {
            let said = String::from_utf8_lossy(&ran.stderr);
            let said: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
            let from = said.len().saturating_sub(6);
            return Err(format!("Yosys refused it:\n{}", said[from..].join("\n")));
        }
        fs::read_to_string(work.join("out.json")).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(&work);
    let json = ran?;

    let done = creda_schem::hierarchy::convert(&json, top, keep)?;
    if done.blocks.iter().any(|block| block.name == done.top) {
        return Err(format!(
            "`{top}` itself cannot be drawn: bring it in as a block, without --hierarchy"
        ));
    }

    // The project: its drawings first, then the blocks they place.
    let modules_dir = dir.join("modules");
    fs::create_dir_all(&modules_dir).map_err(|e| format!("{}: {e}", modules_dir.display()))?;
    let name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(top)
        .to_owned();
    let mut format = file::format_of(done.modules.iter());
    if !done.blocks.is_empty() {
        format = format.max(3);
    }
    let project_file = file::ProjectFile {
        name,
        top: done.top.clone(),
        format,
        power_up: None,
    };
    let path = dir.join("creda.toml");
    fs::write(&path, write_project_file(&project_file))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    for module in &done.modules {
        let path = modules_dir.join(format!("{}.ron", module.name));
        fs::write(&path, write_module(module)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for block in &done.blocks {
        let mut files = Vec::new();
        for module in std::iter::once(&block.module).chain(&block.under) {
            let file = defines.get(module).ok_or_else(|| {
                format!("no file given defines `{module}`, which `{}` needs", block.name)
            })?;
            if !files.contains(file) {
                files.push(file.clone());
            }
        }
        let given: Vec<String> = block
            .params
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        println!("`{}`: a Verilog block, as {}", block.name, block.why);
        import(dir, &files, Some(&block.module), &given, Some(&block.name), false)?;
    }
    for line in &done.repeats {
        println!("made a module: {line}");
    }
    println!(
        "{} modules drawn of {} cells of Yosys's, {} Verilog blocks",
        done.modules.len(),
        done.cells,
        done.blocks.len()
    );
    lay_out(dir, &[])?;
    check(dir)
}
