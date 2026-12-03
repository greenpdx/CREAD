//! A client of the LibreLane server (see `docs/librelane-server-api.md`):
//! a run sent, its status and log followed, its files listed and taken
//! back. The server runs the flow; nothing of LibreLane is here.
//!
//! The server's seven own calls (runs listed, a run sent, its status, its
//! log, its files listed, one file read, a run deleted), and three of its
//! shortcuts, for what they know that the client should not have to:
//! `outputs`, where the key results are (not searched for among a
//! thousand paths); `netlist`, whatever the design is called; and `sdf`,
//! a corner by its parts, not by a folder name made up here. Everything
//! else a run made is a file of the run, read the one way.

#[cfg(feature = "client")]
pub mod http;
pub mod timing;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
#[cfg(any(feature = "client", test))]
use serde_json::json;

/// The server when neither the environment nor `.env` names one: one on
/// this machine.
pub const DEFAULT_SERVER: &str = "https://localhost:8080";

/// A setting from the environment, or else from `.env` in the current
/// folder (`KEY=value` lines, as `.env.example` shows), if it is set.
#[cfg(feature = "client")]
fn setting(key: &str) -> Option<String> {
    let value = std::env::var(key).ok().or_else(|| {
        let text = std::fs::read_to_string(".env").ok()?;
        text.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
        })
    })?;
    (!value.is_empty()).then_some(value)
}

/// A server, and the token for it if it asks for one.
#[derive(Clone, Debug)]
pub struct Server {
    pub url: String,
    pub token: Option<String>,
    /// A certificate to trust (PEM): the server's own, when it is
    /// self-signed.
    pub ca: Option<PathBuf>,
}

/// A run to send: the top module, its files by flat name, LibreLane's
/// config keys, the PDK, and a name for it.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub design_name: String,
    pub name: Option<String>,
    pub files: BTreeMap<String, String>,
    pub config: serde_json::Map<String, Value>,
    pub pdk: Option<String>,
    /// How long it may take, in seconds, if not the server's own limit;
    /// up to the most the server allows.
    pub timeout_s: Option<u64>,
}

/// What the server says of a run.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub id: String,
    /// `queued`, `running`, `succeeded` or `failed`.
    pub status: String,
    pub design_name: String,
    pub name: String,
    pub pdk: String,
    pub runtime_s: Option<f64>,
    pub size_bytes: Option<u64>,
    pub metrics: BTreeMap<String, Value>,
    pub error: Option<String>,
}

impl Status {
    pub fn finished(&self) -> bool {
        self.status == "succeeded" || self.status == "failed"
    }
}

/// Which runs to list: each filter is left out when empty.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub design: String,
    pub user: String,
    pub status: String,
    pub name: String,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

/// A file of a run: its path in the run, its size and when it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub size: u64,
    pub mtime: f64,
}

/// A file taken back: its path and contents.
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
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

/// The metrics a run is judged by that it has, each said and its value
/// written out.
pub fn summary_rows(metrics: &BTreeMap<String, Value>) -> Vec<(&'static str, String)> {
    SUMMARY
        .iter()
        .filter_map(|&(key, said)| {
            let value = metrics.get(key)?;
            let value = match value.as_f64() {
                Some(number) if number != 0.0 && number.abs() < 0.01 => format!("{number:.3e}"),
                Some(number) if number.fract() != 0.0 => format!("{number:.4}"),
                _ => value.to_string(),
            };
            Some((said, value))
        })
        .collect()
}

/// The metrics said plainly, one a line.
pub fn summary(metrics: &BTreeMap<String, Value>) -> String {
    summary_rows(metrics)
        .iter()
        .map(|(said, value)| format!("  {said:<24} {value}\n"))
        .collect()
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

/// Text as it may stand in a URL: letters, digits and `-._~` as they are,
/// `/` too where `slashes` says so, every other byte as `%XX`.
pub fn escape(text: &str, slashes: bool) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || (slashes && byte == b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(feature = "client")]
impl Server {
    /// The server `CREDA_FLOW_SERVER` names, with `CREDA_FLOW_TOKEN` and
    /// the certificate `CREDA_FLOW_CA` names, from the environment or
    /// `.env`; or [`DEFAULT_SERVER`].
    pub fn from_env() -> Server {
        Server {
            url: setting("CREDA_FLOW_SERVER").unwrap_or_else(|| DEFAULT_SERVER.to_owned()),
            token: setting("CREDA_FLOW_TOKEN"),
            ca: setting("CREDA_FLOW_CA").map(PathBuf::from),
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
        let response = http::request(&self.url(path), method, &headers, body, self.ca.as_deref())?;
        let value: Value = serde_json::from_slice(&response.body).map_err(|_| {
            format!(
                "{path}: the server answered {}: {}",
                response.status,
                response.text().trim()
            )
        })?;
        if response.status >= 400 {
            return Err(format!("{path}: {}", said(response.status, &value)));
        }
        Ok(value)
    }

    /// The runs it has, newest first, those the filter lets through.
    pub fn runs(&self, filter: &Filter) -> Result<Vec<Status>, String> {
        let mut query = Vec::new();
        for (key, value) in [
            ("design", &filter.design),
            ("user", &filter.user),
            ("status", &filter.status),
            ("name", &filter.name),
        ] {
            if !value.is_empty() {
                query.push(format!("{key}={}", escape(value, false)));
            }
        }
        for (key, value) in [("limit", filter.limit), ("offset", filter.offset)] {
            if let Some(value) = value {
                query.push(format!("{key}={value}"));
            }
        }
        let mut path = "/api/runs".to_owned();
        if !query.is_empty() {
            path = format!("{path}?{}", query.join("&"));
        }
        match self.json("GET", &path, &[])? {
            Value::Array(runs) => Ok(runs.iter().map(status_of).collect()),
            other => Err(format!("/api/runs: not a list: {other}")),
        }
    }

    /// Sends a run; its id.
    pub fn submit(&self, job: &Job) -> Result<String, String> {
        let mut body =
            json!({"design_name": job.design_name, "files": job.files, "config": job.config});
        if let Some(pdk) = &job.pdk {
            body["pdk"] = json!(pdk);
        }
        if let Some(name) = &job.name {
            body["name"] = json!(name);
        }
        if let Some(limit) = job.timeout_s {
            body["timeout_s"] = json!(limit);
        }
        let reply = self.json("POST", "/api/runs", body.to_string().as_bytes())?;
        reply
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("no id in {reply}"))
    }

    pub fn status(&self, id: &str) -> Result<Status, String> {
        Ok(status_of(&self.json(
            "GET",
            &format!("/api/runs/{}", escape(id, false)),
            &[],
        )?))
    }

    /// Stops a run: one queued before it runs, one running as it is. What
    /// the server then says of it: a running one is `stopping` until its
    /// LibreLane has ended.
    pub fn stop(&self, id: &str) -> Result<Value, String> {
        self.json(
            "POST",
            &format!("/api/runs/{}/stop", escape(id, false)),
            b"{}",
        )
    }

    /// A run made again of a run's job: `changes` as the server takes them,
    /// `{"config": {KEY: value or null}, "name", "pdk", "timeout_s"}`. Its
    /// id.
    pub fn again(&self, id: &str, changes: &Value) -> Result<String, String> {
        let reply = self.json(
            "POST",
            &format!("/api/runs/{}/again", escape(id, false)),
            changes.to_string().as_bytes(),
        )?;
        reply
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("no id in {reply}"))
    }

    /// LibreLane's settings, as the server's LibreLane has them: each its
    /// `name`, `type`, `default`, `units`, `pdk`, `steps` and
    /// `description`.
    pub fn variables(&self) -> Result<Vec<Value>, String> {
        match self.json("GET", "/api/variables", &[])? {
            Value::Array(list) => Ok(list),
            other => Err(format!("/api/variables: not a list: {other}")),
        }
    }

    /// Deletes a finished run.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.json("DELETE", &format!("/api/runs/{}", escape(id, false)), &[])
            .map(|_| ())
    }

    /// Follows a run's log, each line given to `each`, until the run ends.
    pub fn follow(&self, id: &str, mut each: impl FnMut(&str)) -> Result<(), String> {
        let mut path = format!("/api/runs/{}/log", escape(id, false));
        if let Some(token) = &self.token {
            path.push_str(&format!("?token={}", escape(token, false)));
        }
        let mut ending = false;
        let status = http::lines(
            &self.url(&path),
            &self.headers(),
            self.ca.as_deref(),
            |line| {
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
            },
        )?;
        if status != 200 {
            return Err(format!("the log of {id}: the server answered {status}"));
        }
        Ok(())
    }

    /// The files of a run, those under `prefix` if it is not empty.
    pub fn files(&self, id: &str, prefix: &str) -> Result<Vec<File>, String> {
        let mut path = format!("/api/runs/{}/files", escape(id, false));
        if !prefix.is_empty() {
            path.push_str(&format!("?prefix={}", escape(prefix, false)));
        }
        let listed = self.json("GET", &path, &[])?;
        let listed = listed
            .as_array()
            .or_else(|| listed.get("files").and_then(Value::as_array))
            .ok_or_else(|| format!("{path}: not a list of files"))?;
        Ok(listed
            .iter()
            .filter_map(|file| {
                Some(File {
                    path: file.get("path")?.as_str()?.to_owned(),
                    size: file.get("size").and_then(Value::as_u64).unwrap_or(0),
                    mtime: file.get("mtime").and_then(Value::as_f64).unwrap_or(0.0),
                })
            })
            .collect())
    }

    /// One file of a run.
    pub fn file(&self, id: &str, path: &str) -> Result<Vec<u8>, String> {
        self.bytes(
            &format!(
                "/api/runs/{}/files/{}",
                escape(id, false),
                escape(path, true)
            ),
            id,
        )
        .map_err(|error| format!("`{path}`: {error}"))
    }

    /// Where a run's key results are: `netlist`, `powered_netlist`, `gds`,
    /// `def`, `lef`, `odb`, `sdc`, `metrics`, `render` as paths in the
    /// run, and `sdf`, `lib`, `spef` as lists of corners, each with its
    /// `path`.
    pub fn outputs(&self, id: &str) -> Result<Value, String> {
        self.json(
            "GET",
            &format!("/api/runs/{}/outputs", escape(id, false)),
            &[],
        )
    }

    /// The final gate-level netlist, with power pins if `powered`.
    pub fn netlist(&self, id: &str, powered: bool) -> Result<Vec<u8>, String> {
        let query = if powered { "?powered=true" } else { "" };
        self.bytes(
            &format!("/api/runs/{}/netlist{query}", escape(id, false)),
            id,
        )
    }

    /// The SDF of one corner: `rc` of `nom`, `min` or `max`, `process` of
    /// `tt`, `ss` or `ff`.
    pub fn sdf(&self, id: &str, rc: &str, process: &str) -> Result<Vec<u8>, String> {
        self.bytes(
            &format!(
                "/api/runs/{}/sdf?rc={}&process={}",
                escape(id, false),
                escape(rc, false),
                escape(process, false)
            ),
            id,
        )
    }

    fn bytes(&self, path: &str, id: &str) -> Result<Vec<u8>, String> {
        let response = http::request(
            &self.url(path),
            "GET",
            &self.headers(),
            &[],
            self.ca.as_deref(),
        )?;
        if response.status != 200 {
            let error = serde_json::from_slice(&response.body)
                .map(|value: Value| said(response.status, &value))
                .unwrap_or_else(|_| format!("{} {}", response.status, response.text().trim()));
            return Err(format!("{path} of {id}: {error}"));
        }
        Ok(response.body)
    }

    /// The SDF of a corner named whole, as `nom_tt_025C_1v80`.
    pub fn sdf_corner(&self, id: &str, corner: &str) -> Result<Vec<u8>, String> {
        self.bytes(
            &format!(
                "/api/runs/{}/sdf?corner={}",
                escape(id, false),
                escape(corner, false)
            ),
            id,
        )
    }

    /// Several files of a run in one request, in the order asked: each
    /// its contents, or why it could not be read (too large, gone).
    pub fn read_many(
        &self,
        id: &str,
        paths: &[String],
    ) -> Result<Vec<Result<Entry, String>>, String> {
        let body = serde_json::json!({ "paths": paths }).to_string();
        let reply = self.json(
            "POST",
            &format!("/api/runs/{}/files", escape(id, false)),
            body.as_bytes(),
        )?;
        let Value::Array(items) = reply else {
            return Err(format!("/api/runs/{id}/files: not a list: {reply}"));
        };
        if items.len() != paths.len() {
            return Err(format!(
                "/api/runs/{id}/files: {} files asked for, {} given",
                paths.len(),
                items.len()
            ));
        }
        Ok(items
            .iter()
            .zip(paths)
            .map(|(item, path)| {
                if let Some(error) = item.get("error").and_then(Value::as_str) {
                    return Err(format!("{path}: {error}"));
                }
                let content = item
                    .get("content")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{path}: no content"))?;
                let data = match item.get("encoding").and_then(Value::as_str) {
                    Some("base64") => {
                        base64(content).ok_or_else(|| format!("{path}: not base64"))?
                    }
                    _ => content.as_bytes().to_vec(),
                };
                Ok(Entry {
                    path: path.clone(),
                    data,
                })
            })
            .collect())
    }

    /// The files of a run under each of `prefixes`, taken back many to a
    /// request (as many as the server takes: 200, and well under 50 MB);
    /// one too large for that read on its own.
    pub fn take(&self, id: &str, prefixes: &[&str]) -> Result<Vec<Entry>, String> {
        const MOST: usize = 200;
        const BYTES: u64 = 40 << 20;
        let mut listed = Vec::new();
        for prefix in prefixes {
            listed.extend(self.files(id, prefix)?);
        }
        let mut entries = Vec::new();
        let mut batch: Vec<String> = Vec::new();
        let mut size = 0;
        let flush = |batch: &mut Vec<String>, entries: &mut Vec<Entry>| -> Result<(), String> {
            if batch.is_empty() {
                return Ok(());
            }
            for (path, read) in batch.clone().into_iter().zip(self.read_many(id, batch)?) {
                entries.push(match read {
                    Ok(entry) => entry,
                    Err(_) => Entry {
                        data: self.file(id, &path)?,
                        path,
                    },
                });
            }
            batch.clear();
            Ok(())
        };
        for file in listed {
            if file.size > BYTES {
                flush(&mut batch, &mut entries)?;
                size = 0;
                let data = self.file(id, &file.path)?;
                entries.push(Entry {
                    path: file.path,
                    data,
                });
                continue;
            }
            if batch.len() == MOST || size + file.size > BYTES {
                flush(&mut batch, &mut entries)?;
                size = 0;
            }
            size += file.size;
            batch.push(file.path);
        }
        flush(&mut batch, &mut entries)?;
        Ok(entries)
    }
}

/// Bytes written as base64, as the server sends a file that is not text.
pub fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let digits: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let digits = digits
        .strip_suffix(b"==")
        .or_else(|| digits.strip_suffix(b"="))
        .unwrap_or(&digits);
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        let mut word = 0u32;
        for (at, c) in chunk.iter().enumerate() {
            word |= value(*c)? << (18 - 6 * at);
        }
        let bytes = word.to_be_bytes();
        let count = match chunk.len() {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return None,
        };
        out.extend_from_slice(&bytes[1..1 + count]);
    }
    Some(out)
}

/// An error as the server says it: its status and its `error`, or the
/// whole answer.
#[cfg(feature = "client")]
fn said(status: u16, value: &Value) -> String {
    let error = value
        .get("error")
        .and_then(Value::as_str)
        .map_or_else(|| value.to_string(), str::to_owned);
    format!("{status} {error}")
}

#[cfg(feature = "client")]
fn status_of(value: &Value) -> Status {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Status {
        id: text("id").unwrap_or_default(),
        status: text("status").unwrap_or_default(),
        design_name: text("design_name").unwrap_or_default(),
        name: text("name").unwrap_or_default(),
        pdk: text("pdk").unwrap_or_default(),
        runtime_s: value.get("runtime_s").and_then(Value::as_f64),
        size_bytes: value.get("size_bytes").and_then(Value::as_u64),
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

/// Writes files taken back under `folder`; the paths written. A path that
/// would leave the folder is refused.
pub fn unpack(entries: &[Entry], folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    for entry in entries {
        let relative = Path::new(&entry.path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(format!(
                "`{}` would be written outside {}",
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
    fn base64_is_read_as_the_server_writes_it() {
        assert_eq!(base64("AAYAAv+A").unwrap(), [0, 6, 0, 2, 0xff, 0x80]);
        assert_eq!(base64("aGk=").unwrap(), b"hi");
        assert_eq!(base64("aA==").unwrap(), b"h");
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8h").unwrap(), b"hello!");
        assert_eq!(base64("").unwrap(), b"");
        assert!(base64("a$==").is_none());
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

    #[test]
    fn text_escaped_for_a_url() {
        assert_eq!(escape("a b/c&d=é", false), "a%20b%2Fc%26d%3D%C3%A9");
        assert_eq!(
            escape("project/runs/run/final/gds/top.gds", true),
            "project/runs/run/final/gds/top.gds"
        );
        assert_eq!(escape("x?y#z", true), "x%3Fy%23z");
    }
}
