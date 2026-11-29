//! The client against a server of its own: a job sent, its log followed
//! to its end, its status and archive taken, the way the LibreLane server
//! answers them.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use creda_flow::{Job, Server};

/// A tar.gz of one file.
fn archive(path: &str, data: &[u8]) -> Vec<u8> {
    let mut block = [0u8; 512];
    block[..path.len()].copy_from_slice(path.as_bytes());
    block[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    block[156] = b'0';
    let mut tar = block.to_vec();
    tar.extend_from_slice(data);
    tar.resize(tar.len().div_ceil(512) * 512 + 1024, 0);
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    gz.extend(miniz_oxide::deflate::compress_to_vec(&tar, 6));
    gz.extend([0; 8]);
    gz
}

#[test]
fn a_job_sent_followed_and_taken_back() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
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
            seen.push((line.trim().to_owned(), String::from_utf8(body).unwrap()));
            let path = line.split_whitespace().nth(1).unwrap();
            let reply: Vec<u8> = match path {
                "/api/jobs" => b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\n\r\n{\"id\": \"0123456789ab\", \"status\": \"queued\"}".to_vec(),
                // The log in chunks, broken mid-line, as a stream comes.
                "/api/jobs/0123456789ab/log" => {
                    let events = ": ping\n\ndata: [1/3] Yosys\n\ndata: [2/3] Open";
                    let rest = "ROAD\n\ndata: [3/3] done\n\nevent: end\ndata: [job succeeded]\n\n";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{events}\r\n{:x}\r\n{rest}\r\n0\r\n\r\n",
                        events.len(),
                        rest.len()
                    )
                    .into_bytes()
                }
                "/api/jobs/0123456789ab" => {
                    // The status in two chunks, as a server may send it.
                    let body = "{\"id\": \"0123456789ab\", \"status\": \"succeeded\", \"metrics\": {\"design__instance__count__stdcell\": 124, \"timing__setup__ws\": 1.88, \"route__drc_errors\": 0}}";
                    let (first, second) = body.split_at(30);
                    format!(
                        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
                        first.len(),
                        second.len()
                    )
                    .into_bytes()
                }
                _ => {
                    let gz = archive("final/metrics.json", b"{\"design__instance__count__stdcell\": 124}");
                    let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", gz.len()).into_bytes();
                    reply.extend(gz);
                    reply
                }
            };
            stream.write_all(&reply).unwrap();
        }
        seen
    });
    let client = Server {
        url: format!("http://127.0.0.1:{port}"),
        token: None,
    };
    let mut job = Job {
        design_name: "top".to_owned(),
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
    assert_eq!(status.metrics["design__instance__count__stdcell"], 124);
    assert!(creda_flow::clean(&status.metrics).is_empty());
    let entries = client.archive(&id).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "final/metrics.json");
    let seen = server.join().unwrap();
    assert_eq!(seen[0].0, "POST /api/jobs HTTP/1.1");
    let sent: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
    assert_eq!(sent["design_name"], "top");
    assert_eq!(sent["files"]["adder4.v"], "module top(); endmodule\n");
    assert_eq!(sent["config"]["CLOCK_PERIOD"], 10);
    assert!(
        sent.get("pdk").is_none(),
        "no pdk unless asked: the server's own"
    );
}

#[test]
fn an_error_is_said_as_the_server_says_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        let _ = stream.read(&mut buffer);
        stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\n\r\n{\"error\": \"file names may not have paths\"}")
            .unwrap();
    });
    let client = Server {
        url: format!("http://127.0.0.1:{port}"),
        token: None,
    };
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
fn unpacking_stays_in_its_folder() {
    let dir = std::env::temp_dir().join(format!("creda_flow_unpack_{}", std::process::id()));
    let bad = [creda_flow::archive::Entry {
        path: "../outside".to_owned(),
        data: vec![],
    }];
    assert!(creda_flow::unpack(&bad, &dir).is_err());
}
