//! `creda flow`: designs sent to the LibreLane server, and what came of
//! them brought back.

use std::path::{Path, PathBuf};

use creda_flow::{Filter, Job, Server};
use serde_json::Value;

/// Whether the server answers, and what it has run.
pub fn doctor(server: &Server) -> Result<(), String> {
    println!("server: {}", server.url);
    let runs = server.runs(&Filter::default())?;
    println!("answers: ok");
    let count = |status: &str| runs.iter().filter(|run| run.status == status).count();
    println!(
        "runs: {} ({} succeeded, {} failed, {} running, {} queued)",
        runs.len(),
        count("succeeded"),
        count("failed"),
        count("running"),
        count("queued")
    );
    if let Some(last) = runs.first() {
        println!("newest: {} {} {}", last.id, last.status, last.name);
    }
    Ok(())
}

/// The runs the server has, newest first, one a line.
pub fn runs(server: &Server, filter: &Filter) -> Result<(), String> {
    for run in server.runs(filter)? {
        let cells = run
            .metrics
            .get("design__instance__count__stdcell")
            .map(ToString::to_string)
            .unwrap_or_default();
        println!(
            "{}  {:<9}  {:<12} {:<20} {:<8} {:>6}  {:>5} cells",
            run.id,
            run.status,
            run.design_name,
            run.name,
            run.pdk,
            run.runtime_s.map_or(String::new(), |s| format!("{s:.0}s")),
            cells
        );
    }
    Ok(())
}

/// The files of a run, with their sizes.
pub fn files(server: &Server, id: &str, prefix: &str) -> Result<(), String> {
    for file in server.files(id, prefix)? {
        println!("{:>10}  {}", file.size, file.path);
    }
    Ok(())
}

/// One file of a run, to standard output or to a file.
pub fn get(server: &Server, id: &str, path: &str, out: Option<&Path>) -> Result<(), String> {
    let data = server.file(id, path)?;
    match out {
        Some(out) => {
            std::fs::write(out, &data).map_err(|error| format!("{}: {error}", out.display()))
        }
        None => std::io::Write::write_all(&mut std::io::stdout(), &data)
            .map_err(|error| error.to_string()),
    }
}

/// Where a run's files are read from: its folder, if it was taken back
/// into one, else the server.
enum Source<'a> {
    Folder(PathBuf),
    Server(&'a Server, &'a str),
}

impl Source<'_> {
    /// A file of the run, if it has it.
    fn text(&self, path: &str) -> Result<Option<String>, String> {
        match self {
            Source::Folder(folder) => Ok(std::fs::read(folder.join(path))
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())),
            Source::Server(server, id) => {
                if server.files(id, path)?.iter().all(|file| file.path != path) {
                    return Ok(None);
                }
                server
                    .file(id, path)
                    .map(|bytes| Some(String::from_utf8_lossy(&bytes).into_owned()))
            }
        }
    }

    /// The corners the run has a setup report for.
    fn corners(&self) -> Result<Vec<String>, String> {
        let paths: Vec<String> = match self {
            Source::Folder(folder) => std::fs::read_dir(folder.join("reports/timing"))
                .map(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .map(|entry| {
                            format!(
                                "reports/timing/{}/max.rpt",
                                entry.file_name().to_string_lossy()
                            )
                        })
                        .filter(|path| folder.join(path).is_file())
                        .collect()
                })
                .unwrap_or_default(),
            Source::Server(server, id) => server
                .files(id, "reports/timing/")?
                .into_iter()
                .map(|file| file.path)
                .collect(),
        };
        let mut corners: Vec<String> = paths
            .iter()
            .filter_map(|path| {
                path.strip_prefix("reports/timing/")?
                    .strip_suffix("/max.rpt")
                    .map(ToOwned::to_owned)
            })
            .collect();
        corners.sort_by_key(|corner| (!corner.starts_with("nom_tt"), corner.clone()));
        Ok(corners)
    }

    /// The final netlist, for the registers' own names.
    fn netlist(&self) -> Option<String> {
        match self {
            Source::Folder(folder) => {
                let found = std::fs::read_dir(folder.join("project/runs/run/final/nl")).ok()?;
                let path = found
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| path.to_string_lossy().ends_with(".nl.v"))?;
                std::fs::read_to_string(path).ok()
            }
            Source::Server(server, id) => server
                .netlist(id, false)
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        }
    }
}

/// Why a run is slow, and what might help: see `creda_flow::timing`.
pub fn slow(
    server: &Server,
    id: &str,
    corner: Option<&str>,
    every: bool,
    out: &Path,
) -> Result<(), String> {
    let folder = out.join(id);
    let source = if folder.join("reports/timing").is_dir() {
        Source::Folder(folder)
    } else {
        Source::Server(server, id)
    };
    let corners = source.corners()?;
    let corner = match corner {
        Some(corner) if corners.iter().any(|one| one == corner) => corner.to_owned(),
        Some(corner) => {
            return Err(format!(
                "run {id} has no setup report for corner {corner}; it has {}",
                corners.join(", ")
            ));
        }
        None => corners.first().cloned().ok_or_else(|| {
            format!("run {id} has no setup report (reports/timing/<corner>/max.rpt)")
        })?,
    };
    let report = source
        .text(&format!("reports/timing/{corner}/max.rpt"))?
        .ok_or_else(|| format!("run {id}: no reports/timing/{corner}/max.rpt"))?;
    let violators = source.text(&format!("reports/timing/{corner}/violator_list.rpt"))?;
    let netlist = source.netlist();
    let analysis = creda_flow::timing::analyse(&report, violators.as_deref(), netlist.as_deref());
    println!("run {id}, corner {corner}");
    print!("{}", creda_flow::timing::to_text(&analysis, every));
    Ok(())
}

/// A job from a job file, as the server takes it (`design_name`,
/// `files`, `config`, `pdk`), with files named on the command line added
/// and settings over it.
pub struct Request {
    pub job_file: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub top: Option<String>,
    pub set: Vec<String>,
    pub pdk: Option<String>,
    pub name: Option<String>,
    /// How long it may take, in seconds.
    pub timeout: Option<u64>,
}

pub(crate) fn job_of(request: &Request) -> Result<Job, String> {
    let mut job = Job::default();
    if let Some(path) = &request.job_file {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let value: Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        job.design_name = value
            .get("design_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if let Some(files) = value.get("files").and_then(Value::as_object) {
            for (name, text) in files {
                let text = text
                    .as_str()
                    .ok_or_else(|| format!("{}: the file `{name}` is not text", path.display()))?;
                job.files.insert(name.clone(), text.to_owned());
            }
        }
        if let Some(config) = value.get("config").and_then(Value::as_object) {
            job.config = config.clone();
        }
        job.pdk = value.get("pdk").and_then(Value::as_str).map(str::to_owned);
        job.name = value.get("name").and_then(Value::as_str).map(str::to_owned);
        job.timeout_s = value.get("timeout_s").and_then(Value::as_u64);
    }
    for path in &request.files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("{}: no file name", path.display()))?;
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        job.files.insert(name.to_owned(), text);
    }
    if let Some(top) = &request.top {
        job.design_name = top.clone();
    }
    for setting in &request.set {
        let (key, value) = setting_of(setting)?;
        job.config.insert(key, value);
    }
    if request.pdk.is_some() {
        job.pdk = request.pdk.clone();
    }
    job.name = request.name.clone().or_else(|| job.name.take());
    if request.timeout.is_some() {
        job.timeout_s = request.timeout;
    }
    if job.design_name.is_empty() {
        return Err("which module is the top? name it with --top".to_owned());
    }
    if job.files.is_empty() {
        return Err("no Verilog to send: name the files, or a job file with them".to_owned());
    }
    Ok(job)
}

/// A setting given as `KEY=VALUE`: a number, a list, true or false as
/// JSON; anything else as text.
fn setting_of(setting: &str) -> Result<(String, Value), String> {
    let (key, value) = setting
        .split_once('=')
        .ok_or_else(|| format!("`{setting}`: a setting is KEY=VALUE"))?;
    let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned()));
    Ok((key.to_owned(), value))
}

/// The step a line of LibreLane's log starts, if it starts one.
fn step_of(line: &str) -> Option<&str> {
    let after = line.split_once("Running '")?.1;
    Some(&after[..after.find('\'')?])
}

/// Sends a job, prints its log as it comes (or only its steps), takes its
/// results into `out/<id>`, and says how it went.
pub fn run(server: &Server, request: &Request, out: &Path, quiet: bool) -> Result<(), String> {
    let job = job_of(request)?;
    let id = server.submit(&job)?;
    println!(
        "run {id}: {} on {}, {} file(s)",
        job.design_name,
        job.pdk.as_deref().unwrap_or("the server's PDK"),
        job.files.len()
    );
    see_through(server, &id, out, quiet)
}

/// A run made again of another's job, settings given and taken away, its
/// name and time limit if given; followed and its results taken as `run`
/// does.
pub struct Again {
    pub set: Vec<String>,
    pub unset: Vec<String>,
    pub name: Option<String>,
    pub timeout: Option<u64>,
}

pub fn again(
    server: &Server,
    from: &str,
    changes: &Again,
    out: &Path,
    quiet: bool,
) -> Result<(), String> {
    let mut config = serde_json::Map::new();
    for setting in &changes.set {
        let (key, value) = setting_of(setting)?;
        config.insert(key, value);
    }
    for key in &changes.unset {
        config.insert(key.clone(), Value::Null);
    }
    let mut body = serde_json::json!({"config": config});
    if let Some(name) = &changes.name {
        body["name"] = Value::from(name.as_str());
    }
    if let Some(limit) = changes.timeout {
        body["timeout_s"] = Value::from(limit);
    }
    let id = server.again(from, &body)?;
    println!(
        "run {id}: run {from} again, {} setting(s) changed",
        changes.set.len() + changes.unset.len()
    );
    see_through(server, &id, out, quiet)
}

/// Stops a run.
pub fn stop(server: &Server, id: &str) -> Result<(), String> {
    let said = server.stop(id)?;
    if said.get("stopping").and_then(Value::as_bool) == Some(true) {
        println!("run {id}: stopping; it fails as stopped once LibreLane has ended");
    } else {
        println!("run {id}: stopped before it ran");
    }
    Ok(())
}

/// LibreLane's settings, those whose name or description has `matching`
/// in it (any case): each its name, default and units, and what it is.
pub fn variables(server: &Server, matching: Option<&str>) -> Result<(), String> {
    let wanted = matching.map(str::to_ascii_lowercase);
    for variable in server.variables()? {
        let text = |key: &str| {
            variable
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let name = text("name");
        let description = text("description");
        if let Some(wanted) = &wanted
            && !name.to_ascii_lowercase().contains(wanted)
            && !description.to_ascii_lowercase().contains(wanted)
        {
            continue;
        }
        let default = match variable.get("default") {
            None | Some(Value::Null) => String::new(),
            Some(value) => format!(" = {value}"),
        };
        let units = match text("units") {
            "" => String::new(),
            units => format!(" {units}"),
        };
        println!("{name}{default}{units}  ({})", text("type"));
        if !description.is_empty() {
            println!("    {description}");
        }
    }
    Ok(())
}

/// Follows a run sent, prints its log as it comes (or only its steps),
/// takes its results into `out/<id>`, and says how it went.
fn see_through(server: &Server, id: &str, out: &Path, quiet: bool) -> Result<(), String> {
    let id = id.to_owned();
    server.follow(&id, |line| {
        if !quiet {
            println!("  {line}");
        } else if let Some(step) = step_of(line) {
            // A step of the flow: `Running 'Yosys.Synthesis' at` in the log.
            println!("  {step}");
        } else if line.contains("ERROR") {
            println!("  {line}");
        }
    })?;
    let status = server.status(&id)?;
    println!("run {id}: {}", status.status);
    let folder = out.join(&id);
    // The results and the reports, file by file: `final/` as LibreLane
    // leaves it, under the run's project.
    match server.take(&id, &["project/runs/run/final/", "reports/"]) {
        Ok(entries) => {
            let written = creda_flow::unpack(&entries, &folder)?;
            println!("results: {} files in {}", written.len(), folder.display());
            // The key results, where the server says they are.
            let outputs = server.outputs(&id).unwrap_or_default();
            for key in ["gds", "netlist", "render", "metrics"] {
                if let Some(path) = outputs.get(key).and_then(Value::as_str) {
                    println!("  {key:<8} {}", folder.join(path).display());
                }
            }
        }
        Err(error) => println!("results: none taken: {error}"),
    }
    if status.status != "succeeded" {
        return Err(format!(
            "run {id} {}: {}",
            status.status,
            status.error.unwrap_or_default()
        ));
    }
    print!("{}", creda_flow::summary(&status.metrics));
    let wrong = creda_flow::clean(&status.metrics);
    if wrong.is_empty() {
        println!("clean: no DRC, LVS or antenna errors, and timing met");
        Ok(())
    } else {
        Err(format!("run {id} is not clean: {}", wrong.join("; ")))
    }
}
