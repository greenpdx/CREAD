//! Project folders: reading them, checking them, and rewriting them in
//! the form creda writes.

use std::fs;
use std::path::{Path, PathBuf};

use creda_core::elab::elaborate;
use creda_core::netlist::Netlist;
use creda_schem::file::{self, has_comments, read_project, write_module, write_project_file};
use creda_schem::{Project, lower};
use creda_sim::Kernel;
use creda_wave::vcd::Vcd;

/// The text of `creda.toml`, and of each file in `modules/` with its
/// name, in name order.
struct Files {
    project: String,
    modules: Vec<(String, String)>,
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
    Ok(Files { project, modules })
}

fn read(dir: &Path) -> Result<(Files, Project), String> {
    let files = read_files(dir)?;
    let project = read_project(&files.project, &files.modules)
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
