//! `creda flow`: designs sent to the LibreLane server, and what came of
//! them brought back.

use std::path::{Path, PathBuf};

use creda_flow::{Job, Server};
use serde_json::Value;

/// Whether the server answers, and what it has run.
pub fn doctor(server: &Server) -> Result<(), String> {
    println!("server: {}", server.url);
    if !server.health()? {
        return Err(format!("{} answers, but says it is not well", server.url));
    }
    println!("health: ok");
    let jobs = server.jobs()?;
    let count = |status: &str| jobs.iter().filter(|job| job.status == status).count();
    println!(
        "jobs: {} ({} succeeded, {} failed, {} running, {} queued)",
        jobs.len(),
        count("succeeded"),
        count("failed"),
        count("running"),
        count("queued")
    );
    if let Some(last) = jobs.first() {
        println!("newest: {} {}", last.id, last.status);
    }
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
}

fn job_of(request: &Request) -> Result<Job, String> {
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
        let (key, value) = setting
            .split_once('=')
            .ok_or_else(|| format!("`{setting}`: a setting is KEY=VALUE"))?;
        // A number, a list, true or false as JSON; anything else as text.
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned()));
        job.config.insert(key.to_owned(), value);
    }
    if request.pdk.is_some() {
        job.pdk = request.pdk.clone();
    }
    if job.design_name.is_empty() {
        return Err("which module is the top? name it with --top".to_owned());
    }
    if job.files.is_empty() {
        return Err("no Verilog to send: name the files, or a job file with them".to_owned());
    }
    Ok(job)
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
        "job {id}: {} on {}, {} file(s)",
        job.design_name,
        job.pdk.as_deref().unwrap_or("the server's PDK"),
        job.files.len()
    );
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
    println!("job {id}: {}", status.status);
    let folder = out.join(&id);
    match server.archive(&id) {
        Ok(entries) => {
            let written = creda_flow::unpack(&entries, &folder)?;
            println!("results: {} files in {}", written.len(), folder.display());
            for wanted in [
                "final/gds",
                "final/nl",
                "final/render",
                "final/metrics.json",
            ] {
                if let Some(path) = written.iter().find(|path| {
                    path.strip_prefix(&folder)
                        .is_ok_and(|path| path.starts_with(wanted))
                }) {
                    println!("  {}", path.display());
                }
            }
        }
        Err(error) => println!("results: none taken: {error}"),
    }
    if status.status != "succeeded" {
        return Err(format!(
            "job {id} {}: {}",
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
        Err(format!("job {id} is not clean: {}", wrong.join("; ")))
    }
}
