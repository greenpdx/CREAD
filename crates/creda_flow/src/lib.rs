//! A client of the LibreLane server (see `docs/librelane-server-api.md`):
//! a job sent, its status and log followed, its results taken back and
//! unpacked. The server runs the flow; nothing of LibreLane is here.

pub mod archive;
pub mod http;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The server, from the container, unless `CREDA_FLOW_SERVER` says
/// otherwise.
pub const DEFAULT_SERVER: &str = "http://192.0.2.10:8080";

/// A server, and the token for it if it asks for one.
#[derive(Clone, Debug)]
pub struct Server {
    pub url: String,
    pub token: Option<String>,
}

/// A job to send: the top module, its files by flat name, LibreLane's
/// config keys, and the PDK.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub design_name: String,
    pub files: BTreeMap<String, String>,
    pub config: serde_json::Map<String, Value>,
    pub pdk: Option<String>,
}

/// What the server says of a job.
#[derive(Clone, Debug)]
pub struct Status {
    pub id: String,
    /// `queued`, `running`, `succeeded` or `failed`.
    pub status: String,
    pub metrics: BTreeMap<String, Value>,
    pub error: Option<String>,
}

impl Status {
    pub fn finished(&self) -> bool {
        self.status == "succeeded" || self.status == "failed"
    }
}

/// The metrics a run is judged by, in order, with how each is said.
pub const SUMMARY: [(&str, &str); 11] = [
    ("design__instance__count__stdcell", "cells"),
    ("design__instance__area", "cell area, um^2"),
    ("design__die__area", "die area, um^2"),
    ("timing__setup__ws", "worst setup slack, ns"),
    ("timing__hold__ws", "worst hold slack, ns"),
    ("power__total", "power, W"),
    ("route__drc_errors", "DRC errors, routing"),
    ("magic__drc_error__count", "DRC errors, Magic"),
    ("klayout__drc_error__count", "DRC errors, KLayout"),
    ("design__lvs_error__count", "LVS errors"),
    ("antenna__violating__nets", "antenna violations"),
];

/// The metrics said plainly, one a line.
pub fn summary(metrics: &BTreeMap<String, Value>) -> String {
    let mut out = String::new();
    for (key, said) in SUMMARY {
        if let Some(value) = metrics.get(key) {
            let value = match value.as_f64() {
                Some(number) if number != 0.0 && number.abs() < 0.01 => format!("{number:.3e}"),
                Some(number) if number.fract() != 0.0 => format!("{number:.4}"),
                _ => value.to_string(),
            };
            out.push_str(&format!("  {said:<24} {value}\n"));
        }
    }
    out
}

/// Whether a run is clean: no DRC, LVS or antenna errors, and timing met.
pub fn clean(metrics: &BTreeMap<String, Value>) -> Vec<String> {
    let mut wrong = Vec::new();
    for key in [
        "route__drc_errors",
        "magic__drc_error__count",
        "klayout__drc_error__count",
        "design__lvs_error__count",
        "antenna__violating__nets",
    ] {
        if let Some(count) = metrics.get(key).and_then(Value::as_f64)
            && count != 0.0
        {
            wrong.push(format!("{key} is {count}"));
        }
    }
    for key in ["timing__setup__ws", "timing__hold__ws"] {
        if let Some(slack) = metrics.get(key).and_then(Value::as_f64)
            && slack < 0.0
        {
            wrong.push(format!("{key} is {slack}, timing not met"));
        }
    }
    wrong
}

impl Server {
    /// The server `CREDA_FLOW_SERVER` names, with `CREDA_FLOW_TOKEN`, or
    /// the one from the container.
    pub fn from_env() -> Server {
        Server {
            url: std::env::var("CREDA_FLOW_SERVER").unwrap_or_else(|_| DEFAULT_SERVER.to_owned()),
            token: std::env::var("CREDA_FLOW_TOKEN")
                .ok()
                .filter(|token| !token.is_empty()),
        }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        self.token
            .iter()
            .map(|token| ("Authorization", format!("Bearer {token}")))
            .collect()
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.url.trim_end_matches('/'))
    }

    fn json(&self, method: &str, path: &str, body: &[u8]) -> Result<Value, String> {
        let mut headers = self.headers();
        if !body.is_empty() {
            headers.push(("Content-Type", "application/json".to_owned()));
        }
        let response = http::request(&self.url(path), method, &headers, body)?;
        let value: Value = serde_json::from_slice(&response.body).map_err(|_| {
            format!(
                "{path}: the server answered {}: {}",
                response.status,
                response.text().trim()
            )
        })?;
        if response.status >= 400 {
            let error = value
                .get("error")
                .and_then(Value::as_str)
                .map_or_else(|| response.text(), str::to_owned);
            return Err(format!("{path}: {} {error}", response.status));
        }
        Ok(value)
    }

    /// Whether the server answers.
    pub fn health(&self) -> Result<bool, String> {
        Ok(self
            .json("GET", "/healthz", &[])?
            .get("ok")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// The jobs it has, newest first.
    pub fn jobs(&self) -> Result<Vec<Status>, String> {
        match self.json("GET", "/api/jobs", &[])? {
            Value::Array(jobs) => Ok(jobs.iter().map(status_of).collect()),
            other => Err(format!("/api/jobs: not a list: {other}")),
        }
    }

    /// Sends a job; its id.
    pub fn submit(&self, job: &Job) -> Result<String, String> {
        let mut body =
            json!({"design_name": job.design_name, "files": job.files, "config": job.config});
        if let Some(pdk) = &job.pdk {
            body["pdk"] = json!(pdk);
        }
        let reply = self.json("POST", "/api/jobs", body.to_string().as_bytes())?;
        reply
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("no id in {reply}"))
    }

    pub fn status(&self, id: &str) -> Result<Status, String> {
        Ok(status_of(&self.json(
            "GET",
            &format!("/api/jobs/{id}"),
            &[],
        )?))
    }

    /// Follows a job's log, each line given to `each`, until the job ends.
    pub fn follow(&self, id: &str, mut each: impl FnMut(&str)) -> Result<(), String> {
        let mut path = format!("/api/jobs/{id}/log");
        if let Some(token) = &self.token {
            path.push_str(&format!("?token={token}"));
        }
        let mut ending = false;
        let status = http::lines(&self.url(&path), &self.headers(), |line| {
            if line == "event: end" {
                ending = true;
            } else if let Some(data) = line
                .strip_prefix("data: ")
                .or_else(|| line.strip_prefix("data:"))
            {
                if ending {
                    return false;
                }
                each(data);
            }
            true
        })?;
        if status != 200 {
            return Err(format!("the log of {id}: the server answered {status}"));
        }
        Ok(())
    }

    /// The results of a finished job, its archive's files.
    pub fn archive(&self, id: &str) -> Result<Vec<archive::Entry>, String> {
        let response = http::request(
            &self.url(&format!("/api/jobs/{id}/archive")),
            "GET",
            &self.headers(),
            &[],
        )?;
        if response.status != 200 {
            return Err(format!(
                "the archive of {id}: the server answered {}: {}",
                response.status,
                response.text().trim()
            ));
        }
        archive::untar(&archive::gunzip(&response.body)?)
    }
}

fn status_of(value: &Value) -> Status {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Status {
        id: text("id").unwrap_or_default(),
        status: text("status").unwrap_or_default(),
        metrics: value
            .get("metrics")
            .and_then(Value::as_object)
            .map(|metrics| {
                metrics
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        error: text("error"),
    }
}

/// Writes the files of an archive under `folder`; the paths written. A
/// path that would leave the folder is refused.
pub fn unpack(entries: &[archive::Entry], folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for entry in entries {
        let relative = Path::new(&entry.path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(format!(
                "the archive's `{}` would be written outside {}",
                entry.path,
                folder.display()
            ));
        }
        let path = folder.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        std::fs::write(&path, &entry.data)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn a_run_said_plainly() {
        let said = summary(&metrics(&[
            ("design__instance__count__stdcell", json!(124)),
            ("timing__setup__ws", json!(1.887_963)),
            ("power__total", json!(2.99e-5)),
        ]));
        assert_eq!(
            said,
            "  cells                    124\n  worst setup slack, ns    1.8880\n  power, W                 2.990e-5\n"
        );
    }

    #[test]
    fn a_run_not_clean_says_why() {
        assert!(
            clean(&metrics(&[
                ("route__drc_errors", json!(0)),
                ("timing__setup__ws", json!(0.5))
            ]))
            .is_empty()
        );
        let wrong = clean(&metrics(&[
            ("magic__drc_error__count", json!(3)),
            ("timing__setup__ws", json!(-0.25)),
            ("timing__hold__ws", json!(0.1)),
        ]));
        assert_eq!(
            wrong,
            [
                "magic__drc_error__count is 3",
                "timing__setup__ws is -0.25, timing not met"
            ]
        );
    }
}
