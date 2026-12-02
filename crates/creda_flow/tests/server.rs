//! The client against a server of its own, answering the seven calls the
//! way the LibreLane server does (a run sent, its log followed to its end,
//! its status, its runs listed, its files listed and read, many at once
//! too, a run deleted) and the three shortcuts used: the outputs, the
//! netlist, an SDF by its parts or by its corner's name.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use creda_flow::{Filter, Job, Server};

/// What the stand-in has been asked: the request line and the body.
type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A stand-in server: each request answered by `answer` from its method
/// and path, the connection closed after it, as the real one does.
fn stand_in(answer: fn(&str, &str) -> Vec<u8>) -> (Server, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut words = line.split_whitespace();
            let method = words.next().unwrap().to_owned();
            let path = words.next().unwrap().to_owned();
            kept.lock()
                .unwrap()
                .push((format!("{method} {path}"), String::from_utf8(body).unwrap()));
            stream.write_all(&answer(&method, &path)).unwrap();
        }
    });
    let server = Server {
        url: format!("http://127.0.0.1:{port}"),
        token: None,
        ca: None,
    };
    (server, seen)
}

/// The same over TLS, with a certificate made for `localhost` alone: the
/// client and that certificate's file.
fn stand_in_tls(answer: fn(&str, &str) -> Vec<u8>) -> (Server, std::path::PathBuf) {
    let pair = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = std::env::temp_dir().join(format!("creda-flow-test-{}.pem", std::process::id()));
    std::fs::write(&cert, pair.cert.pem()).unwrap();
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![pair.cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(pair.signing_key.serialize_der().into()),
        )
        .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let connection = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut tls = rustls::StreamOwned::new(connection, stream.unwrap());
            let mut reader = BufReader::new(&mut tls);
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue; // a client that did not trust the certificate
            }
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
            }
            let mut words = line.split_whitespace();
            let (method, path) = (
                words.next().unwrap().to_owned(),
                words.next().unwrap().to_owned(),
            );
            tls.write_all(&answer(&method, &path)).unwrap();
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    });
    let server = Server {
        url: format!("https://localhost:{port}"),
        token: None,
        ca: Some(cert.clone()),
    };
    (server, cert)
}

#[test]
fn over_https_with_the_servers_own_certificate() {
    let (client, cert) = stand_in_tls(adder);
    // A status (chunked), its log followed as it comes, and files listed.
    assert_eq!(client.status("0123456789ab").unwrap().id, "0123456789ab");
    let mut lines = Vec::new();
    client
        .follow("0123456789ab", |line| lines.push(line.to_owned()))
        .unwrap();
    assert!(!lines.is_empty());
    assert!(!client.files("0123456789ab", "").unwrap().is_empty());
    // Not trusting it: refused, with what to do.
    let doubtful = Server { ca: None, ..client };
    let error = doubtful.status("0123456789ab").unwrap_err();
    assert!(
        error.contains("not trusted") && error.contains("CREDA_FLOW_CA"),
        "{error}"
    );
    let _ = std::fs::remove_file(cert);
}

fn json(status: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\r\n{body}").into_bytes()
}

/// A body in chunks, broken where `at` says.
fn chunked(head: &str, body: &str, at: usize) -> Vec<u8> {
    let (first, second) = body.split_at(at);
    format!(
        "HTTP/1.1 200 OK\r\n{head}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
        first.len(),
        second.len()
    )
    .into_bytes()
}

const STATUS: &str = "{\"id\": \"0123456789ab\", \"name\": \"adder\", \"design_name\": \"top\", \"pdk\": \"sky130A\", \"status\": \"succeeded\", \"runtime_s\": 26.5, \"size_bytes\": 4300000, \"metrics\": {\"design__instance__count__stdcell\": 124, \"timing__setup__ws\": 1.88, \"route__drc_errors\": 0}}";

const FILES: &str = "[{\"path\": \"flow.log\", \"size\": 9, \"mtime\": 1.5}, {\"path\": \"reports/synthesis/stat.rpt\", \"size\": 5, \"mtime\": 2.0}, {\"path\": \"project/runs/run/final/gds/top.gds\", \"size\": 4, \"mtime\": 3.0}, {\"path\": \"project/runs/run/final/metrics.json\", \"size\": 2, \"mtime\": 3.0}]";

fn adder(method: &str, path: &str) -> Vec<u8> {
    match (method, path) {
        ("POST", "/api/runs") => json(
            "201 Created",
            "{\"id\": \"0123456789ab\", \"status\": \"queued\"}",
        ),
        // The log in chunks, broken mid-line, as a stream comes.
        ("GET", "/api/runs/0123456789ab/log") => chunked(
            "Content-Type: text/event-stream\r\n",
            ": ping\n\ndata: [1/3] Yosys\n\ndata: [2/3] OpenROAD\n\ndata: [3/3] done\n\nevent: end\ndata: [job succeeded]\n\n",
            39,
        ),
        // The status in two chunks, as a server may send it.
        ("GET", "/api/runs/0123456789ab") => chunked("", STATUS, 30),
        ("DELETE", "/api/runs/0123456789ab") => json("200 OK", "{\"deleted\": \"0123456789ab\"}"),
        // Stopped: one running is stopping, one waiting is stopped; one
        // ended is refused.
        ("POST", "/api/runs/0123456789ab/stop") => json(
            "202 Accepted",
            "{\"id\": \"0123456789ab\", \"status\": \"running\", \"stopping\": true}",
        ),
        ("POST", "/api/runs/ended0000000/stop") => {
            json("409 Conflict", "{\"error\": \"run is succeeded\"}")
        }
        ("POST", "/api/runs/0123456789ab/again") => json(
            "201 Created",
            "{\"id\": \"fedcba987654\", \"status\": \"queued\", \"again_of\": \"0123456789ab\"}",
        ),
        ("GET", "/api/variables") => json(
            "200 OK",
            "[{\"name\": \"CLOCK_PERIOD\", \"type\": \"decimal.Decimal\", \"default\": 10.0, \"units\": \"ns\", \"description\": \"The clock period for the design.\"}]",
        ),
        ("DELETE", "/api/runs/running00000") => {
            json("409 Conflict", "{\"error\": \"run is still running\"}")
        }
        ("GET", "/api/runs?status=succeeded&name=adder%204&limit=2") => {
            json("200 OK", &format!("[{STATUS}]"))
        }
        ("GET", "/api/runs/0123456789ab/files") => json("200 OK", FILES),
        ("GET", "/api/runs/0123456789ab/files?prefix=project%2Fruns%2Frun%2Ffinal%2F") => json(
            "200 OK",
            "[{\"path\": \"project/runs/run/final/gds/top.gds\", \"size\": 4, \"mtime\": 3.0}, {\"path\": \"project/runs/run/final/metrics.json\", \"size\": 2, \"mtime\": 3.0}]",
        ),
        ("GET", "/api/runs/0123456789ab/files?prefix=reports%2F") => json(
            "200 OK",
            "[{\"path\": \"reports/synthesis/stat.rpt\", \"size\": 5, \"mtime\": 2.0}]",
        ),
        ("GET", "/api/runs/0123456789ab/files/project/runs/run/final/gds/top.gds") => {
            // Bytes that are not text, as a GDS is, kept as they are.
            let mut reply =
                b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\r\n".to_vec();
            reply.extend([0, 6, 0, 2, 0xff, 0x80]);
            reply
        }
        ("GET", "/api/runs/0123456789ab/files/project/runs/run/final/metrics.json") => {
            json("200 OK", "{}")
        }
        ("GET", "/api/runs/0123456789ab/files/reports/synthesis/stat.rpt") => {
            chunked("Content-Type: text/plain\r\n", "cells 124\n", 4)
        }
        ("GET", "/api/runs/0123456789ab/files/no%20such") => {
            json("404 Not Found", "{\"error\": \"no such file\"}")
        }
        ("GET", "/api/runs/0123456789ab/outputs") => json(
            "200 OK",
            "{\"gds\": \"project/runs/run/final/gds/top.gds\", \"sdf\": [{\"corner\": \"nom_tt_025C_1v80\", \"rc\": \"nom\", \"process\": \"tt\", \"path\": \"project/runs/run/final/sdf/nom_tt_025C_1v80/top__nom_tt_025C_1v80.sdf\"}]}",
        ),
        ("GET", "/api/runs/0123456789ab/netlist") => chunked("", "module top();\nendmodule\n", 7),
        ("GET", "/api/runs/0123456789ab/netlist?powered=true") => {
            json("200 OK", "module top(VPWR);")
        }
        ("GET", "/api/runs/0123456789ab/sdf?rc=max&process=ss") => json("200 OK", "(DELAYFILE)"),
        ("GET", "/api/runs/0123456789ab/sdf?corner=max_ss_100C_1v60") => {
            json("200 OK", "(DELAYFILE max_ss)")
        }
        // Many at once: text as it is, bytes as base64, one too large to
        // send so, which is then read on its own.
        ("POST", "/api/runs/0123456789ab/files") => json(
            "200 OK",
            "[{\"path\": \"project/runs/run/final/gds/top.gds\", \"size\": 6, \"encoding\": \"base64\", \"content\": \"AAYAAv+A\"}, {\"path\": \"project/runs/run/final/metrics.json\", \"error\": \"file too large for a batch\"}, {\"path\": \"reports/synthesis/stat.rpt\", \"size\": 10, \"encoding\": \"utf-8\", \"content\": \"cells 124\\n\"}]",
        ),
        _ => json("404 Not Found", "{\"error\": \"not found\"}"),
    }
}

#[test]
fn a_run_sent_followed_and_taken_back() {
    let (client, seen) = stand_in(adder);
    let mut job = Job {
        design_name: "top".to_owned(),
        name: Some("adder".to_owned()),
        ..Job::default()
    };
    job.files.insert(
        "adder4.v".to_owned(),
        "module top(); endmodule\n".to_owned(),
    );
    job.config.insert("CLOCK_PERIOD".to_owned(), 10.into());
    let id = client.submit(&job).unwrap();
    assert_eq!(id, "0123456789ab");
    let mut log = Vec::new();
    client
        .follow(&id, |line| log.push(line.to_owned()))
        .unwrap();
    assert_eq!(
        log,
        ["[1/3] Yosys", "[2/3] OpenROAD", "[3/3] done"],
        "the log, whole lines, up to its end"
    );
    let status = client.status(&id).unwrap();
    assert!(status.finished() && status.status == "succeeded");
    assert_eq!(
        (
            status.name.as_str(),
            status.design_name.as_str(),
            status.pdk.as_str()
        ),
        ("adder", "top", "sky130A")
    );
    assert_eq!(
        (status.runtime_s, status.size_bytes),
        (Some(26.5), Some(4_300_000))
    );
    assert_eq!(status.metrics["design__instance__count__stdcell"], 124);
    assert!(creda_flow::clean(&status.metrics).is_empty());
    let entries = client
        .take(&id, &["project/runs/run/final/", "reports/"])
        .unwrap();
    let taken: Vec<_> = entries
        .iter()
        .map(|entry| (entry.path.as_str(), entry.data.as_slice()))
        .collect();
    assert_eq!(
        taken,
        [
            (
                "project/runs/run/final/gds/top.gds",
                &[0, 6, 0, 2, 0xff, 0x80][..]
            ),
            ("project/runs/run/final/metrics.json", b"{}"),
            ("reports/synthesis/stat.rpt", b"cells 124\n"),
        ]
    );
    let seen = seen.lock().unwrap();
    // Read in one request, all three; the one it could not send, on its own.
    let batches: Vec<&(String, String)> = seen
        .iter()
        .filter(|(line, _)| line == "POST /api/runs/0123456789ab/files")
        .collect();
    assert_eq!(batches.len(), 1, "{seen:?}");
    let asked: serde_json::Value = serde_json::from_str(&batches[0].1).unwrap();
    assert_eq!(
        asked["paths"],
        serde_json::json!([
            "project/runs/run/final/gds/top.gds",
            "project/runs/run/final/metrics.json",
            "reports/synthesis/stat.rpt"
        ])
    );
    let single: Vec<&str> = seen
        .iter()
        .map(|(line, _)| line.as_str())
        .filter(|line| line.starts_with("GET /api/runs/0123456789ab/files/"))
        .collect();
    assert_eq!(
        single,
        ["GET /api/runs/0123456789ab/files/project/runs/run/final/metrics.json"]
    );
    assert_eq!(seen[0].0, "POST /api/runs");
    let sent: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(sent["design_name"], "top");
    assert_eq!(sent["name"], "adder");
    assert_eq!(sent["files"]["adder4.v"], "module top(); endmodule\n");
    assert_eq!(sent["config"]["CLOCK_PERIOD"], 10);
    assert!(
        sent.get("pdk").is_none(),
        "no pdk unless asked: the server's own"
    );
    assert!(
        seen.iter()
            .all(|(line, _)| line.contains("/api/runs") && !line.contains("/api/jobs")),
        "the runs calls only, not the old jobs: {seen:?}"
    );
}

#[test]
fn runs_listed_files_listed_a_run_deleted() {
    let (client, seen) = stand_in(adder);
    let runs = client
        .runs(&Filter {
            status: "succeeded".to_owned(),
            name: "adder 4".to_owned(),
            limit: Some(2),
            ..Filter::default()
        })
        .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, "0123456789ab");
    let files = client.files("0123456789ab", "").unwrap();
    assert_eq!(
        files
            .iter()
            .map(|file| (file.path.as_str(), file.size))
            .collect::<Vec<_>>(),
        [
            ("flow.log", 9),
            ("reports/synthesis/stat.rpt", 5),
            ("project/runs/run/final/gds/top.gds", 4),
            ("project/runs/run/final/metrics.json", 2)
        ]
    );
    assert_eq!(files[0].mtime, 1.5);
    let error = client.file("0123456789ab", "no such").unwrap_err();
    assert!(
        error.contains("404") && error.contains("no such file"),
        "{error}"
    );
    let outputs = client.outputs("0123456789ab").unwrap();
    assert_eq!(outputs["gds"], "project/runs/run/final/gds/top.gds");
    assert_eq!(outputs["sdf"][0]["process"], "tt");
    assert_eq!(
        client.netlist("0123456789ab", false).unwrap(),
        b"module top();\nendmodule\n"
    );
    assert_eq!(
        client.netlist("0123456789ab", true).unwrap(),
        b"module top(VPWR);"
    );
    assert_eq!(
        client.sdf("0123456789ab", "max", "ss").unwrap(),
        b"(DELAYFILE)"
    );
    assert_eq!(
        client
            .sdf_corner("0123456789ab", "max_ss_100C_1v60")
            .unwrap(),
        b"(DELAYFILE max_ss)"
    );
    let error = client.sdf("0123456789ab", "nom", "xx").unwrap_err();
    assert!(error.contains("404"), "{error}");
    client.delete("0123456789ab").unwrap();
    let error = client.delete("running00000").unwrap_err();
    assert!(
        error.contains("409") && error.contains("still running"),
        "{error}"
    );
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|(line, _)| line == "DELETE /api/runs/0123456789ab")
    );
}

#[test]
fn an_error_is_said_as_the_server_says_it() {
    let (client, _) = stand_in(|_, _| {
        json(
            "400 Bad Request",
            "{\"error\": \"file names may not have paths\"}",
        )
    });
    let error = client
        .submit(&Job {
            design_name: "top".to_owned(),
            ..Job::default()
        })
        .unwrap_err();
    assert!(
        error.contains("400") && error.contains("file names may not have paths"),
        "{error}"
    );
}

#[test]
fn files_taken_back_stay_in_their_folder() {
    let dir = std::env::temp_dir().join(format!("creda_flow_unpack_{}", std::process::id()));
    let bad = [creda_flow::Entry {
        path: "../outside".to_owned(),
        data: vec![],
    }];
    assert!(creda_flow::unpack(&bad, &dir).is_err());
}

#[test]
fn a_run_is_stopped_and_made_again_and_the_settings_listed() {
    let (client, seen) = stand_in(adder);
    let stopping = client.stop("0123456789ab").unwrap();
    assert_eq!(stopping["stopping"], true);
    assert_eq!(
        client.stop("ended0000000").unwrap_err(),
        "/api/runs/ended0000000/stop: 409 run is succeeded"
    );
    let changes = serde_json::json!({"config": {"CLOCK_PERIOD": 40, "FP_CORE_UTIL": null}, "timeout_s": 14400});
    assert_eq!(
        client.again("0123456789ab", &changes).unwrap(),
        "fedcba987654"
    );
    let variables = client.variables().unwrap();
    assert_eq!(
        (variables.len(), variables[0]["name"].as_str()),
        (1, Some("CLOCK_PERIOD"))
    );
    // What was sent: a body for each, the changes as given.
    let seen = seen.lock().unwrap();
    let sent = |line: &str| {
        seen.iter()
            .find(|(each, _)| each == line)
            .map(|(_, body)| body.clone())
    };
    assert_eq!(
        sent("POST /api/runs/0123456789ab/stop").as_deref(),
        Some("{}")
    );
    let again: serde_json::Value =
        serde_json::from_str(&sent("POST /api/runs/0123456789ab/again").unwrap()).unwrap();
    assert_eq!(again, changes);
}

#[test]
fn a_run_sent_with_a_time_limit_says_it() {
    let (client, seen) = stand_in(adder);
    let job = Job {
        design_name: "top".into(),
        files: [("top.v".to_owned(), "module top; endmodule".to_owned())].into(),
        timeout_s: Some(14400),
        ..Job::default()
    };
    client.submit(&job).unwrap();
    let seen = seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(
        &seen
            .iter()
            .find(|(line, _)| line == "POST /api/runs")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(body["timeout_s"], 14400);
}
