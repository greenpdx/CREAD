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
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use serde_json::{Value, json};
use tower_http::cors::{Any, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::{Config, Open, session_open};

/// The largest body taken: a design's files.
const MOST: usize = 32 << 20;

/// The agent: its token, and the sessions it holds open, by id. Cloned for
/// each request; the clones share the sessions.
#[derive(Clone, Default)]
pub struct Agent {
    pub token: Option<String>,
    open: Arc<Mutex<HashMap<String, Arc<Mutex<Open>>>>>,
}

/// An answer: its status, its type, its body.
pub struct Answer {
    pub status: u16,
    pub kind: String,
    pub body: Vec<u8>,
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let kind =
            HeaderValue::from_str(&self.kind).unwrap_or(HeaderValue::from_static("text/plain"));
        (status, [(header::CONTENT_TYPE, kind)], self.body).into_response()
    }
}

fn json_answer(status: u16, value: &Value) -> Answer {
    Answer {
        status,
        kind: "application/json".into(),
        body: value.to_string().into_bytes(),
    }
}

fn text_answer(text: String) -> Answer {
    Answer {
        status: 200,
        kind: "text/plain; charset=utf-8".into(),
        body: text.into_bytes(),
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

/// What is not there a 404, else a conflict: a session that cannot be.
fn conflict(why: String) -> Answer {
    if why.starts_with("there is no") {
        refused(404, &why)
    } else {
        refused(409, &why)
    }
}

fn config() -> Result<Config, Answer> {
    Config::load().map_err(|why| refused(503, &why))
}

/// A request's body as JSON: none is `null`.
fn body_of(body: Result<Bytes, BytesRejection>) -> Result<Value, Answer> {
    let body = match body {
        Ok(body) => body,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return Err(refused(413, "more than 32 MB"));
        }
        Err(rejection) => return Err(refused(400, &rejection.body_text())),
    };
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&body)
        .map_err(|error| refused(400, &format!("the body is not JSON: {error}")))
}

/// Work that calls `aws` or SSH, on a thread that may wait.
async fn blocking(work: impl FnOnce() -> Result<Answer, Answer> + Send + 'static) -> Answer {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(refused(500, &error.to_string())))
        .unwrap_or_else(|answer| answer)
}

type Agent_ = State<Agent>;
type Sent = Result<Bytes, BytesRejection>;

async fn health(State(agent): Agent_) -> Answer {
    json_answer(
        200,
        &json!({"agent": "creda-aws", "token": agent.token.is_some()}),
    )
}

async fn doctor(State(agent): Agent_) -> Answer {
    blocking(move || agent.doctor()).await
}

async fn setup(sent: Sent) -> Answer {
    blocking(move || Agent::setup(&body_of(sent)?)).await
}

async fn limit(sent: Sent) -> Answer {
    blocking(move || {
        let limit = body_of(sent)?["limit"]
            .as_f64()
            .ok_or_else(|| refused(400, "a limit wants `limit`: dollars an hour"))?;
        let config = crate::ready::set_limit(limit).map_err(|why| refused(400, &why))?;
        Ok(json_answer(200, &json!({"limit": config.limit_per_hour})))
    })
    .await
}

async fn costs() -> Answer {
    blocking(|| {
        let config = config()?;
        let running = crate::ready::running(&config).map_err(failed)?;
        Ok(json_answer(
            200,
            &crate::ready::costs_json(&config, &running),
        ))
    })
    .await
}

async fn runs() -> Answer {
    blocking(Agent::runs).await
}

async fn build(sent: Sent) -> Answer {
    blocking(move || Agent::build(&body_of(sent)?)).await
}

async fn run(Path(id): Path<String>) -> Answer {
    blocking(move || Agent::run(&id)).await
}

async fn build_stop(Path(id): Path<String>) -> Answer {
    blocking(move || {
        crate::build_stop(&config()?, &id).map_err(failed)?;
        Ok(json_answer(200, &json!({"id": id, "stopped": true})))
    })
    .await
}

async fn log(Path(id): Path<String>) -> Answer {
    blocking(move || crate::log(&config()?, &id).map(text_answer).map_err(failed)).await
}

async fn reports(Path(id): Path<String>) -> Answer {
    blocking(move || {
        let names = crate::reports(&config()?, &id).map_err(failed)?;
        Ok(json_answer(200, &json!({"reports": names})))
    })
    .await
}

async fn report(Path((id, name)): Path<(String, String)>) -> Answer {
    blocking(move || {
        let text = crate::report(&config()?, &id, &name).map_err(|why| refused(400, &why))?;
        let text =
            text.ok_or_else(|| refused(404, &format!("there is no report {name} of run {id}")))?;
        Ok(text_answer(text))
    })
    .await
}

async fn sessions() -> Answer {
    blocking(Agent::sessions).await
}

async fn start(sent: Sent) -> Answer {
    blocking(move || Agent::start(&body_of(sent)?)).await
}

async fn stop(State(agent): Agent_, Path(id): Path<String>) -> Answer {
    blocking(move || agent.stop(&id)).await
}

async fn map(Path(id): Path<String>) -> Answer {
    blocking(move || {
        let config = config()?;
        let map = config
            .aws()
            .read(&format!("s3://{}/sessions/{id}/map.json", config.bucket))
            .map_err(failed)?;
        let map = map.ok_or_else(|| refused(404, &format!("there is no session {id}")))?;
        Ok(Answer {
            status: 200,
            kind: "application/json".into(),
            body: map.into_bytes(),
        })
    })
    .await
}

async fn io(State(agent): Agent_, Path(id): Path<String>, sent: Sent) -> Answer {
    blocking(move || agent.io(&id, &body_of(sent)?)).await
}

async fn replay(State(agent): Agent_, Path(id): Path<String>, sent: Sent) -> Answer {
    blocking(move || agent.replay(&id, &body_of(sent)?)).await
}

async fn no_call(method: Method, uri: axum::http::Uri) -> Answer {
    let path = uri.path();
    if path == "/api/aws" || path.starts_with("/api/aws/") {
        refused(404, &format!("no call {method} {path}"))
    } else {
        refused(404, "not a call of the agent's: /api/aws/...")
    }
}

/// Every call but `health` wants the agent's token.
async fn guard(State(agent): Agent_, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let open = path.trim_end_matches('/') == "/api/aws/health" || !path.starts_with("/api/aws/");
    if let Some(token) = &agent.token
        && !open
    {
        let said = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|said| said.strip_prefix("Bearer "));
        if said != Some(token.as_str()) {
            return refused(
                401,
                "the agent's token is wanted: `creda aws serve` printed it",
            )
            .into_response();
        }
    }
    next.run(request).await
}

/// The agent's calls, its token wanted, answered cross-origin as the page
/// (cross-origin isolated) needs.
pub fn router(agent: Agent) -> Router {
    Router::new()
        .route("/api/aws/health", get(health))
        .route("/api/aws/doctor", get(doctor))
        .route("/api/aws/setup", post(setup))
        .route("/api/aws/limit", post(limit))
        .route("/api/aws/costs", get(costs))
        .route("/api/aws/runs", get(runs).post(build))
        .route("/api/aws/runs/{id}", get(run).delete(build_stop))
        .route("/api/aws/runs/{id}/log", get(log))
        .route("/api/aws/runs/{id}/reports", get(reports))
        .route("/api/aws/runs/{id}/reports/{name}", get(report))
        .route("/api/aws/sessions", get(sessions).post(start))
        .route("/api/aws/sessions/{id}", delete(stop))
        .route("/api/aws/sessions/{id}/map", get(map))
        .route("/api/aws/sessions/{id}/io", post(io))
        .route("/api/aws/sessions/{id}/replay", post(replay))
        .fallback(no_call)
        .method_not_allowed_fallback(no_call)
        .layer(DefaultBodyLimit::max(MOST))
        .layer(middleware::from_fn_with_state(agent.clone(), guard))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("cross-origin-resource-policy"),
            HeaderValue::from_static("cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
                .max_age(Duration::from_secs(600)),
        )
        .with_state(agent)
}

impl Agent {
    pub fn new(token: Option<String>) -> Agent {
        Agent {
            token,
            open: Arc::default(),
        }
    }

    /// Answers a request as served: its method, its path, its
    /// `Authorization`, its body. For tests and the command line.
    pub fn answer(
        &self,
        method: &str,
        path: &str,
        authorization: Option<&str>,
        body: &[u8],
    ) -> Answer {
        use tower::ServiceExt;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async {
            let mut request = Request::builder().method(method).uri(path);
            if let Some(authorization) = authorization {
                request = request.header(header::AUTHORIZATION, authorization);
            }
            let request = request.body(Body::from(body.to_vec())).expect("a request");
            let response = router(self.clone())
                .oneshot(request)
                .await
                .expect("an answer");
            let status = response.status().as_u16();
            let kind = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|kind| kind.to_str().ok())
                .unwrap_or("")
                .to_owned();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("a body")
                .to_vec();
            Answer { status, kind, body }
        })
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
            .map_err(conflict)?;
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
                let open = Arc::new(Mutex::new(session_open(&config, id).map_err(conflict)?));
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
/// Where the agent's HTTPS certificate is, and the names a certificate
/// made here is for.
pub struct Tls {
    pub cert: PathBuf,
    pub key: PathBuf,
    pub names: Vec<String>,
}

impl Tls {
    /// `aws_cert.pem` and `aws_key.pem` beside the setup, made if not there
    /// for this machine's names, the address it listens on, and `more`.
    pub fn beside_setup(listen: &str, more: &[String]) -> Tls {
        let mut names: Vec<String> = vec!["localhost".into(), "127.0.0.1".into()];
        if let Ok(host) = std::fs::read_to_string("/etc/hostname")
            && !host.trim().is_empty()
        {
            names.push(host.trim().to_owned());
        }
        if let Some((host, _)) = listen.rsplit_once(':') {
            let host = host.trim_matches(['[', ']']);
            if !host.is_empty() && host != "0.0.0.0" && host != "::" {
                names.push(host.to_owned());
            }
        }
        names.extend(more.iter().cloned());
        let mut seen = std::collections::HashSet::new();
        names.retain(|name| seen.insert(name.clone()));
        Tls {
            cert: crate::folder().join("aws_cert.pem"),
            key: crate::folder().join("aws_key.pem"),
            names,
        }
    }

    /// The certificate and key, a self-signed pair made if there are none.
    /// Says whether it made them.
    pub fn ensure(&self) -> Result<bool, String> {
        if self.cert.exists() && self.key.exists() {
            return Ok(false);
        }
        let mut params = rcgen::CertificateParams::new(self.names.clone())
            .map_err(|why| format!("a certificate for {:?}: {why}", self.names))?;
        let mut name = rcgen::DistinguishedName::new();
        name.push(rcgen::DnType::CommonName, "creda aws serve");
        params.distinguished_name = name;
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::minutes(5);
        // At most 825 days: some systems refuse longer.
        params.not_after = now + time::Duration::days(825);
        params.is_ca = rcgen::IsCa::ExplicitNoCa;
        let pair = rcgen::KeyPair::generate().map_err(|why| format!("a key: {why}"))?;
        let made = params
            .self_signed(&pair)
            .map_err(|why| format!("a certificate: {why}"))?;
        for path in [&self.cert, &self.key] {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)
                    .map_err(|why| format!("{}: {why}", folder.display()))?;
            }
        }
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&self.key)
            .and_then(|mut file| file.write_all(pair.serialize_pem().as_bytes()))
            .map_err(|why| format!("{}: {why}", self.key.display()))?;
        std::fs::write(&self.cert, made.pem())
            .map_err(|why| format!("{}: {why}", self.cert.display()))?;
        Ok(true)
    }
}

/// Serves the agent over HTTPS on `listen` until the process ends. `ready`
/// is told the address it took.
pub fn serve(
    agent: Agent,
    listen: &str,
    tls: &Tls,
    ready: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let listener =
        std::net::TcpListener::bind(listen).map_err(|error| format!("{listen}: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    runtime.block_on(async {
        // One provider for the process; a second install is refused, harmlessly.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&tls.cert, &tls.key)
            .await
            .map_err(|error| {
                format!("{} and {}: {error}", tls.cert.display(), tls.key.display())
            })?;
        ready(&address.to_string());
        axum_server::from_tcp_rustls(listener, config)
            .map_err(|error| error.to_string())?
            .serve(router(agent).into_make_service())
            .await
            .map_err(|error| error.to_string())
    })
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
        .and_then(|mut random| std::io::Read::read_exact(&mut random, &mut bytes))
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
