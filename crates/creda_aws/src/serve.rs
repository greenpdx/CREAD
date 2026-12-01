//! The agent's HTTP API, for the page: what `creda aws` does, as the
//! LibreLane server answers, cross-origin, with CORS and
//! `Cross-Origin-Resource-Policy`, as the page (cross-origin isolated)
//! needs. Every call but `health` wants the agent's token, as
//! `Authorization: Bearer TOKEN`: the agent spends money on AWS.
//!
//! | Call | What |
//! | --- | --- |
//! | `GET /api/aws/health` | `{"agent": "creda-aws"}` |
//! | `GET /api/aws/doctor` | `{"ready", "checks": [{"key", "ok", "text", "fix": {"how", "text", "link"}}]}` |
//! | `POST /api/aws/setup` `{"region", "bucket"?, "limit"?}` | `{"said"}`: made ready, or found so |
//! | `POST /api/aws/limit` `{"limit"}` | dollars an hour, at most, for all that runs at once |
//! | `GET /api/aws/costs` | `{"running": [{"kind", "id", "instance", "type", "since", "hourly", "so_far"}], "hourly", "limit", "region", "prices"}` |
//! | `DELETE /api/aws/runs/ID` | its build stopped |
//! | `GET /api/aws/runs/ID/reports` | `{"reports": [name]}` |
//! | `GET /api/aws/runs/ID/reports/NAME` | one, as text |
//! | `GET /api/aws/runs` | `{"runs": [{"id", "top", "build", "detail", "afi", "agfi", "image"}]}` |
//! | `POST /api/aws/runs` `{"files": {name: text}, "top"?}` | `{"id", "said"}`: a build started |
//! | `GET /api/aws/runs/ID` | the run, as listed, and `over` |
//! | `GET /api/aws/runs/ID/log` | its build's log, as text |
//! | `GET /api/aws/sessions` | `{"sessions": [{"id", "run", "instance", "state", "address", "status", "detail"}]}` |
//! | `POST /api/aws/sessions` `{"run"}` | `{"id"}`: an F2 started with the run's AFI |
//! | `DELETE /api/aws/sessions/ID` | its F2 ended |
//! | `GET /api/aws/sessions/ID/map` | the design's map |
//! | `POST /api/aws/sessions/ID/io` `{"set": {input: value}, "step"}` | `{"outputs": {output: "0x…"}, "cycles"}` |
//! | `POST /api/aws/sessions/ID/replay` `{"inputs": [name], "cycles": [[value]]}` | `{"outputs": [name], "cycles": [[value]]}`: each cycle's inputs written, its outputs read, a cycle stepped |

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::{Config, Open, session_open};

/// The largest body taken: a design's files.
const MOST: usize = 32 << 20;

/// The agent: the sessions it holds open, by id.
#[derive(Default)]
pub struct Agent {
    pub token: Option<String>,
    open: Mutex<HashMap<String, Arc<Mutex<Open>>>>,
}

/// An answer: its status, its type, its body.
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
}

fn json_answer(status: u16, value: &Value) -> Answer {
    Answer {
        status,
        kind: "application/json",
        body: value.to_string().into_bytes(),
    }
}

fn refused(status: u16, why: &str) -> Answer {
    json_answer(status, &json!({"error": why}))
}

/// What went wrong, as an answer: what is not there a 404, else a 500.
fn failed(why: String) -> Answer {
    let status = if why.starts_with("there is no") {
        404
    } else {
        500
    };
    refused(status, &why)
}

fn config() -> Result<Config, Answer> {
    Config::load().map_err(|why| refused(503, &why))
}

impl Agent {
    pub fn new(token: Option<String>) -> Agent {
        Agent {
            token,
            open: Mutex::new(HashMap::new()),
        }
    }

    /// Answers a request: its method, its path, its `Authorization`, its body.
    pub fn answer(
        &self,
        method: &str,
        path: &str,
        authorization: Option<&str>,
        body: &[u8],
    ) -> Answer {
        let path = path.split('?').next().unwrap_or(path);
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        if parts.len() < 2 || parts[0] != "api" || parts[1] != "aws" {
            return refused(404, "not a call of the agent's: /api/aws/...");
        }
        let parts = &parts[2..];
        if parts == ["health"] {
            return json_answer(
                200,
                &json!({"agent": "creda-aws", "token": self.token.is_some()}),
            );
        }
        if let Some(token) = &self.token
            && authorization.and_then(|said| said.strip_prefix("Bearer ")) != Some(token.as_str())
        {
            return refused(
                401,
                "the agent's token is wanted: `creda aws serve` printed it",
            );
        }
        let body: Value = if body.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice(body) {
                Ok(value) => value,
                Err(error) => return refused(400, &format!("the body is not JSON: {error}")),
            }
        };
        let result = match (method, parts) {
            ("GET", ["doctor"]) => self.doctor(),
            ("POST", ["setup"]) => Self::setup(&body),
            ("POST", ["limit"]) => {
                let limit = body["limit"]
                    .as_f64()
                    .ok_or_else(|| refused(400, "a limit wants `limit`: dollars an hour"));
                limit
                    .and_then(|limit| {
                        crate::ready::set_limit(limit).map_err(|why| refused(400, &why))
                    })
                    .map(|config| json_answer(200, &json!({"limit": config.limit_per_hour})))
            }
            ("GET", ["costs"]) => config().and_then(|config| {
                let running = crate::ready::running(&config).map_err(failed)?;
                Ok(json_answer(
                    200,
                    &crate::ready::costs_json(&config, &running),
                ))
            }),
            ("DELETE", ["runs", id]) => config().and_then(|config| {
                crate::build_stop(&config, id).map_err(failed)?;
                Ok(json_answer(200, &json!({"id": id, "stopped": true})))
            }),
            ("GET", ["runs", id, "reports"]) => config().and_then(|config| {
                let names = crate::reports(&config, id).map_err(failed)?;
                Ok(json_answer(200, &json!({"reports": names})))
            }),
            ("GET", ["runs", id, "reports", name]) => config().and_then(|config| {
                let text = crate::report(&config, id, name).map_err(|why| refused(400, &why))?;
                let text = text.ok_or_else(|| {
                    refused(404, &format!("there is no report {name} of run {id}"))
                })?;
                Ok(Answer {
                    status: 200,
                    kind: "text/plain; charset=utf-8",
                    body: text.into_bytes(),
                })
            }),
            ("GET", ["runs"]) => Self::runs(),
            ("POST", ["runs"]) => Self::build(&body),
            ("GET", ["runs", id]) => Self::run(id),
            ("GET", ["runs", id, "log"]) => config().and_then(|config| {
                crate::log(&config, id)
                    .map(|text| Answer {
                        status: 200,
                        kind: "text/plain; charset=utf-8",
                        body: text.into_bytes(),
                    })
                    .map_err(failed)
            }),
            ("GET", ["sessions"]) => Self::sessions(),
            ("POST", ["sessions"]) => Self::start(&body),
            ("DELETE", ["sessions", id]) => self.stop(id),
            ("GET", ["sessions", id, "map"]) => config().and_then(|config| {
                let map = config
                    .aws()
                    .read(&format!("s3://{}/sessions/{id}/map.json", config.bucket))
                    .map_err(failed)?;
                let map = map.ok_or_else(|| refused(404, &format!("there is no session {id}")))?;
                Ok(Answer {
                    status: 200,
                    kind: "application/json",
                    body: map.into_bytes(),
                })
            }),
            ("POST", ["sessions", id, "io"]) => self.io(id, &body),
            ("POST", ["sessions", id, "replay"]) => self.replay(id, &body),
            _ => Err(refused(404, &format!("no call {method} {path}"))),
        };
        result.unwrap_or_else(|answer| answer)
    }

    fn doctor(&self) -> Result<Answer, Answer> {
        let config = Config::load();
        let checks =
            crate::ready::checks(config.as_ref().map_err(String::as_str)).map_err(failed)?;
        let ready = checks.iter().all(|check| check.ok);
        Ok(json_answer(
            200,
            &json!({"ready": ready, "checks": checks.iter().map(crate::ready::Check::to_json).collect::<Vec<_>>()}),
        ))
    }

    fn setup(body: &Value) -> Result<Answer, Answer> {
        let region = body["region"]
            .as_str()
            .filter(|region| !region.is_empty())
            .ok_or_else(|| refused(400, "a setup wants a `region` with F2 FPGAs, as us-east-1"))?;
        let profile = Config::load().ok().and_then(|config| config.profile);
        let mut said = Vec::new();
        crate::setup(
            region,
            profile,
            body["bucket"].as_str().filter(|bucket| !bucket.is_empty()),
            None,
            &mut |line| said.push(line.to_owned()),
        )
        .map_err(|why| refused(409, &why))?;
        if let Some(limit) = body["limit"].as_f64() {
            let config = crate::ready::set_limit(limit).map_err(|why| refused(400, &why))?;
            said.push(format!(
                "spending limit: ${:.2} an hour",
                config.limit_per_hour
            ));
        }
        Ok(json_answer(200, &json!({"said": said})))
    }

    fn runs() -> Result<Answer, Answer> {
        let config = config()?;
        let runs = crate::runs_summary(&config).map_err(failed)?;
        let runs: Vec<Value> = runs
            .iter()
            .map(|run| {
                json!({
                    "id": run.id, "top": run.top, "build": run.build, "detail": run.detail,
                    "afi": run.afi.as_ref().map(|(local, _)| local), "agfi": run.afi.as_ref().map(|(_, global)| global),
                    "image": run.image,
                })
            })
            .collect();
        Ok(json_answer(200, &json!({"runs": runs})))
    }

    fn run(id: &str) -> Result<Answer, Answer> {
        let config = config()?;
        let now = crate::status(&config, id).map_err(failed)?;
        Ok(json_answer(
            200,
            &json!({
                "id": id, "build": now.build, "detail": now.detail,
                "afi": now.afi.as_ref().map(|(local, _)| local), "agfi": now.afi.as_ref().map(|(_, global)| global),
                "image": now.image, "over": now.over(),
            }),
        ))
    }

    fn build(body: &Value) -> Result<Answer, Answer> {
        let config = config()?;
        let files = body["files"]
            .as_object()
            .ok_or_else(|| refused(400, "a build wants `files`: {name: text}"))?;
        let mut sources = Vec::new();
        for (name, text) in files {
            let text = text
                .as_str()
                .ok_or_else(|| refused(400, &format!("`{name}` is not text")))?;
            sources.push((name.clone(), text.to_owned()));
        }
        if sources.is_empty() {
            return Err(refused(400, "a build wants a Verilog file at least"));
        }
        let top = body["top"].as_str().filter(|top| !top.is_empty());
        let mut said = Vec::new();
        let id = crate::build(&config, &sources, top, &mut |line| {
            said.push(line.to_owned())
        })
        .map_err(|why| refused(400, &why))?;
        Ok(json_answer(200, &json!({"id": id, "said": said})))
    }

    fn sessions() -> Result<Answer, Answer> {
        let config = config()?;
        let sessions = crate::sessions(&config).map_err(failed)?;
        let sessions: Vec<Value> = sessions
            .iter()
            .map(|up| {
                json!({
                    "id": up.id, "run": up.run, "instance": up.instance, "state": up.state,
                    "address": up.address, "status": up.status, "detail": up.detail,
                })
            })
            .collect();
        Ok(json_answer(200, &json!({"sessions": sessions})))
    }

    fn start(body: &Value) -> Result<Answer, Answer> {
        let config = config()?;
        let run = body["run"]
            .as_str()
            .ok_or_else(|| refused(400, "a session wants a `run`, built"))?;
        let mut said = Vec::new();
        let id = crate::session_start(&config, run, &mut |line| said.push(line.to_owned()))
            .map_err(|why| {
                if why.starts_with("there is no") {
                    refused(404, &why)
                } else {
                    refused(409, &why)
                }
            })?;
        Ok(json_answer(200, &json!({"id": id, "said": said})))
    }

    fn stop(&self, id: &str) -> Result<Answer, Answer> {
        let config = config()?;
        self.open.lock().expect("the sessions").remove(id);
        crate::session_stop(&config, id).map_err(failed)?;
        Ok(json_answer(200, &json!({"id": id, "stopped": true})))
    }

    /// A run's cycles on the session's design: their outputs.
    fn replay(&self, id: &str, body: &Value) -> Result<Answer, Answer> {
        let open = self.opened(id)?;
        let mut open = open.lock().expect("a session");
        let device = &mut open.device;
        let vectors = creda_fpga::compare::inputs_only(&device.inputs, &device.outputs, body)
            .map_err(|why| refused(400, &why))?;
        match creda_fpga::compare::replay(device, &vectors, 256, &mut |_| {}) {
            Ok(readings) => Ok(json_answer(
                200,
                &creda_fpga::compare::readings_json(&vectors.outputs, &readings),
            )),
            Err(why) => {
                drop(open);
                self.open.lock().expect("the sessions").remove(id);
                Err(refused(502, &format!("session {id}: {why}")))
            }
        }
    }

    /// The session's design, opened if it is not: the same SSH for every
    /// call, until one fails.
    fn opened(&self, id: &str) -> Result<Arc<Mutex<Open>>, Answer> {
        let config = config()?;
        let held = self.open.lock().expect("the sessions").get(id).cloned();
        match held {
            Some(open) => Ok(open),
            None => {
                let open = Arc::new(Mutex::new(session_open(&config, id).map_err(|why| {
                    if why.starts_with("there is no") {
                        refused(404, &why)
                    } else {
                        refused(409, &why)
                    }
                })?));
                self.open
                    .lock()
                    .expect("the sessions")
                    .insert(id.to_owned(), open.clone());
                Ok(open)
            }
        }
    }

    fn io(&self, id: &str, body: &Value) -> Result<Answer, Answer> {
        let open = self.opened(id)?;
        let mut open = open.lock().expect("a session");
        let device = &mut open.device;
        let mut writes = Vec::new();
        for (name, value) in body["set"].as_object().into_iter().flatten() {
            let place = device
                .inputs
                .iter()
                .find(|place| &place.name == name)
                .ok_or_else(|| refused(400, &format!("`{}` has no input `{name}`", device.top)))?;
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => {
                    return Err(refused(
                        400,
                        &format!("`{name}`'s value is a number or text"),
                    ));
                }
            };
            writes.push((
                name.clone(),
                creda_fpga::drive::words_of(place.width, &text)
                    .map_err(|why| refused(400, &format!("`{name}`: {why}")))?,
            ));
        }
        let step = body["step"].as_u64().unwrap_or(0);
        let step = u32::try_from(step).map_err(|_| refused(400, "`step` is too many"))?;
        match device.io(&writes, step) {
            Ok(reading) => {
                let outputs: serde_json::Map<String, Value> = reading
                    .outputs
                    .iter()
                    .map(|(name, words)| {
                        (
                            name.clone(),
                            Value::String(creda_fpga::drive::hex_of(words)),
                        )
                    })
                    .collect();
                Ok(json_answer(
                    200,
                    &json!({"outputs": outputs, "cycles": reading.cycles}),
                ))
            }
            Err(why) => {
                drop(open);
                self.open.lock().expect("the sessions").remove(id);
                Err(refused(502, &format!("session {id}: {why}")))
            }
        }
    }
}

/// Serves the agent on `listen`, a thread for each connection, until the
/// process ends. `ready` is told the address it took.
pub fn serve(agent: Arc<Agent>, listen: &str, ready: &mut dyn FnMut(&str)) -> Result<(), String> {
    let listener = TcpListener::bind(listen).map_err(|error| format!("{listen}: {error}"))?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    ready(&address.to_string());
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let agent = agent.clone();
        std::thread::spawn(move || {
            let _ = connection(&agent, stream);
        });
    }
    Ok(())
}

fn connection(agent: &Agent, stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (method, path) = (
        words.next().unwrap_or("").to_owned(),
        words.next().unwrap_or("/").to_owned(),
    );
    let mut length = 0usize;
    let mut authorization = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim().to_owned();
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.parse().unwrap_or(0),
                "authorization" => authorization = Some(value),
                _ => {}
            }
        }
    }
    let answer = if method == "OPTIONS" {
        Answer {
            status: 204,
            kind: "text/plain",
            body: Vec::new(),
        }
    } else if length > MOST {
        refused(413, "more than 32 MB")
    } else {
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        agent.answer(&method, &path, authorization.as_deref(), &body)
    };
    let reason = match answer.status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    write!(
        writer,
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nCross-Origin-Resource-Policy: cross-origin\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        answer.status,
        answer.kind,
        answer.body.len()
    )?;
    writer.write_all(&answer.body)?;
    writer.flush()
}

/// The agent's token, made once: `aws_token` beside the setup, readable by
/// its owner alone.
pub fn token() -> Result<String, String> {
    let path = crate::folder().join("aws_token");
    if let Ok(text) = std::fs::read_to_string(&path)
        && !text.trim().is_empty()
    {
        return Ok(text.trim().to_owned());
    }
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|error| format!("/dev/urandom: {error}"))?;
    let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    std::fs::create_dir_all(crate::folder()).map_err(|error| error.to_string())?;
    std::fs::write(&path, &token).map_err(|error| format!("{}: {error}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| error.to_string())?;
    Ok(token)
}

/// A systemd user unit that runs the agent, `creda` at `program`, and
/// starts it again if it ends.
pub fn unit(program: &std::path::Path, listen: &str) -> String {
    format!(
        "[Unit]\nDescription=CReda's AWS agent: builds and runs on F2 FPGAs, for the page\nAfter=network-online.target\n\n[Service]\nExecStart={} aws serve --listen {listen}\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n",
        program.display()
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_unit_runs_the_agent_and_starts_it_again() {
        let unit = super::unit(
            std::path::Path::new("/home/me/.cargo/bin/creda"),
            "0.0.0.0:8090",
        );
        assert!(
            unit.contains(
                "\nExecStart=/home/me/.cargo/bin/creda aws serve --listen 0.0.0.0:8090\n"
            )
        );
        assert!(
            unit.contains("\nRestart=on-failure\n") && unit.contains("\nWantedBy=default.target\n")
        );
    }
}
