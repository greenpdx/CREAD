//! `creda mcp`: creda as a Model Context Protocol server, over standard
//! input and output, a JSON-RPC message a line. Its tools check and
//! simulate projects (with breakpoints) and read what the LibreLane
//! server has run: its runs, their logs and files, and why one is slow.
//! Starting, running again and stopping runs on the server take hours
//! of its time, so those tools are there only with `--allow-runs`.
//!
//! Most tools run this same program with the matching command and give
//! back what it printed: the command line and the tools say the same.

use std::io::{BufRead, Write};
use std::process::Command;

use serde_json::{Map, Value, json};

/// The most text a tool gives back; more is cut, and said to be.
const MOST: usize = 200_000;

/// The protocol versions this server speaks, the newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: Value,
    /// Only with `--allow-runs`.
    runs: bool,
}

fn tools() -> Vec<Tool> {
    let text = |description: &str| json!({"type": "string", "description": description});
    let id = || text("The run's ID, as flow_runs lists them.");
    let project = || text("The project folder, which holds creda.toml.");
    vec![
        Tool {
            name: "check_project",
            description: "Check a creda project: that every module is well formed and that the project makes a circuit the simulator can run.",
            schema: json!({"type": "object", "properties": {"project": project()}, "required": ["project"]}),
            runs: false,
        },
        Tool {
            name: "play",
            description: "Simulate a project, playing a testbench in Verilog (.v, .sv) or a bench file the editor saved. Gives what the testbench printed; fails if it failed ($error, $fatal, a $display begun FAIL or ERROR) or did not reach $finish.",
            schema: json!({"type": "object", "properties": {
                "project": project(),
                "bench": text("The testbench or bench file."),
                "limit": {"type": "integer", "description": "The latest time it may reach without $finish."},
                "plusargs": {"type": "array", "items": {"type": "string"}, "description": "+name=value arguments, as vvp takes them."},
            }, "required": ["project", "bench"]}),
            runs: false,
        },
        Tool {
            name: "run_project",
            description: "Run a project's top module by hand, as the editor does: clocks and inputs given, a reset held, then cycles until a breakpoint comes true or as many as asked. Breakpoints are SIGNAL CONDITION, the signal by its way down, as cpu.pc or u_soc.u_core.w_PC, the condition == V, != V, > V, < V, >= V, <= V, unknown, changes, rises or falls (V decimal, 0x hex or 0b binary). A value condition stops when it comes to hold. Gives where it stopped and the signals watched, in binary and hex.",
            schema: json!({"type": "object", "properties": {
                "project": project(),
                "clocks": {"type": "object", "additionalProperties": {"type": "integer"}, "description": "Inputs made clocks: name to period, in time units."},
                "set": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Inputs given a value: name to value, as 1, 0x1f or 0b101."},
                "reset": text("An input held 1 for 2 cycles and then 0; NAME=CYCLES for another count, !NAME for one active low."),
                "cycles": {"type": "integer", "description": "At most this many cycles; 1000 if not given."},
                "breakpoints": {"type": "array", "items": {"type": "string"}, "description": "SIGNAL CONDITION, as \"cpu.pc == 0x100\"."},
                "watch": {"type": "array", "items": {"type": "string"}, "description": "Signals whose values to give at the end; the top's ports if none."},
                "zero": {"type": "boolean", "description": "Registers powered up as 0, not X."},
            }, "required": ["project"]}),
            runs: false,
        },
        Tool {
            name: "project_verilog",
            description: "A project's drawing written as Verilog: its top and every module it uses.",
            schema: json!({"type": "object", "properties": {"project": project()}, "required": ["project"]}),
            runs: false,
        },
        Tool {
            name: "flow_runs",
            description: "The LibreLane server's runs, newest first: ID, status, design, name, PDK, run time and cells.",
            schema: json!({"type": "object", "properties": {
                "design": text("Only this design."),
                "status": text("queued, running, succeeded or failed."),
                "name": text("Only runs with this in their name."),
                "limit": {"type": "integer"},
            }}),
            runs: false,
        },
        Tool {
            name: "flow_status",
            description: "A run's status, error if it failed, and its metrics.",
            schema: json!({"type": "object", "properties": {"id": id()}, "required": ["id"]}),
            runs: false,
        },
        Tool {
            name: "flow_log",
            description: "The last lines of a run's log.",
            schema: json!({"type": "object", "properties": {"id": id(), "lines": {"type": "integer", "description": "How many; 200 if not given."}}, "required": ["id"]}),
            runs: false,
        },
        Tool {
            name: "flow_slow",
            description: "Why a run is slow: its failing paths grouped by the registers they start and end at (or the five slowest if none fail), the slowest taken apart into clock, logic, buffers, delay cells and wires, and what might help, each with why and the LibreLane setting where there is one.",
            schema: json!({"type": "object", "properties": {
                "id": id(),
                "corner": text("As nom_tt_025C_1v80; the nominal typical one if not given."),
                "every": {"type": "boolean", "description": "Every failing endpoint as well."},
            }, "required": ["id"]}),
            runs: false,
        },
        Tool {
            name: "flow_files",
            description: "The files of a run, with their sizes.",
            schema: json!({"type": "object", "properties": {"id": id(), "prefix": text("Only those under this, as reports/.")}, "required": ["id"]}),
            runs: false,
        },
        Tool {
            name: "flow_read",
            description: "One file of a run, as text.",
            schema: json!({"type": "object", "properties": {
                "id": id(),
                "path": text("Its path in the run, as flow_files lists it."),
                "max_bytes": {"type": "integer", "description": "Cut after this many bytes; 100000 if not given."},
            }, "required": ["id", "path"]}),
            runs: false,
        },
        Tool {
            name: "flow_variables",
            description: "LibreLane's settings as the server's LibreLane has them: each its default, units and what it is for.",
            schema: json!({"type": "object", "properties": {"matching": text("Only those with this in their name or description.")}}),
            runs: false,
        },
        Tool {
            name: "flow_again",
            description: "Run a run again on the LibreLane server, its sources and settings with some changed. Gives the new run's ID at once; it takes as long as the run did (often hours). Follow it with flow_status.",
            schema: json!({"type": "object", "properties": {
                "id": id(),
                "set": {"type": "object", "description": "Settings changed: name to its value, as JSON."},
                "unset": {"type": "array", "items": {"type": "string"}, "description": "Settings taken away."},
                "name": text("A name for the new run."),
            }, "required": ["id"]}),
            runs: true,
        },
        Tool {
            name: "flow_submit",
            description: "Send a job file (design_name, files, config, pdk) to the LibreLane server. Gives the new run's ID at once.",
            schema: json!({"type": "object", "properties": {
                "job": text("The job file."),
                "set": {"type": "object", "description": "Settings over the job's: name to its value, as JSON."},
                "name": text("A name for the run."),
            }, "required": ["job"]}),
            runs: true,
        },
        Tool {
            name: "flow_stop",
            description: "Stop a run on the LibreLane server: one waiting, or one running where it is.",
            schema: json!({"type": "object", "properties": {"id": id()}, "required": ["id"]}),
            runs: true,
        },
    ]
}

/// Serves until standard input ends.
pub fn serve(allow_runs: bool) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(message) => answer(&message, allow_runs),
            Err(error) => Some(
                json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("not JSON: {error}")}}),
            ),
        };
        if let Some(answer) = answer {
            writeln!(stdout, "{answer}").map_err(|error| error.to_string())?;
            stdout.flush().map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// The answer to one message, or none to a notification.
pub fn answer(message: &Value, allow_runs: bool) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            let version = VERSIONS
                .iter()
                .find(|version| **version == asked)
                .unwrap_or(&VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "creda", "version": env!("CARGO_PKG_VERSION")},
                "instructions": if allow_runs {
                    "creda: check and simulate projects (run_project stops at breakpoints), and read and start runs on the LibreLane server. flow_again, flow_submit and flow_stop change what the server runs; a run takes hours."
                } else {
                    "creda: check and simulate projects (run_project stops at breakpoints), and read what the LibreLane server has run. Starting runs is off; start the server with --allow-runs for it."
                },
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(
            json!({"tools": tools().iter().filter(|tool| allow_runs || !tool.runs).map(|tool| json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.schema,
        })).collect::<Vec<_>>()}),
        ),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match tools().iter().find(|tool| tool.name == name) {
                None => Err((-32602, format!("no tool `{name}`"))),
                Some(tool) if tool.runs && !allow_runs => Ok(said(
                    format!(
                        "{name} starts or stops runs on the LibreLane server, which is off: start `creda mcp --allow-runs` for it"
                    ),
                    true,
                )),
                Some(_) => Ok(match call(name, &arguments) {
                    Ok(text) => said(text, false),
                    Err(text) => said(text, true),
                }),
            }
        }
        _ => Err((-32601, format!("no method `{method}`"))),
    };
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

fn said(mut text: String, error: bool) -> Value {
    if text.len() > MOST {
        let mut cut = MOST;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… cut here: there is more");
    }
    json!({"content": [{"type": "text", "text": text}], "isError": error})
}

fn string(arguments: &Value, key: &str) -> Option<String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn needed(arguments: &Value, key: &str) -> Result<String, String> {
    string(arguments, key).ok_or_else(|| format!("`{key}` is needed"))
}

fn number(arguments: &Value, key: &str) -> Option<u64> {
    arguments.get(key).and_then(Value::as_u64)
}

fn strings(arguments: &Value, key: &str) -> Vec<String> {
    arguments
        .get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// `{"A": 1}` as `["A=1"]`: strings as they are, anything else as JSON.
fn pairs(arguments: &Value, key: &str) -> Vec<String> {
    arguments
        .get(key)
        .and_then(Value::as_object)
        .map(|object| {
            object
                .iter()
                .map(|(name, value)| match value {
                    Value::String(text) => format!("{name}={text}"),
                    other => format!("{name}={other}"),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// This program run with these arguments: what it printed, an error if
/// it failed.
fn creda(arguments: &[String]) -> Result<String, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|error| error.to_string())?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr);
    if !errors.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&errors);
    }
    if output.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

fn call(name: &str, arguments: &Value) -> Result<String, String> {
    let mut args: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(|item| (*item).to_owned()));
    match name {
        "check_project" => push(&["check", &needed(arguments, "project")?]),
        "project_verilog" => push(&["verilog", &needed(arguments, "project")?]),
        "play" => {
            push(&[
                "play",
                &needed(arguments, "project")?,
                &needed(arguments, "bench")?,
            ]);
            if let Some(limit) = number(arguments, "limit") {
                push(&["--limit", &limit.to_string()]);
            }
            for plusarg in strings(arguments, "plusargs") {
                push(&["--plusarg", &plusarg]);
            }
        }
        "run_project" => {
            push(&["run", &needed(arguments, "project")?]);
            for clock in pairs(arguments, "clocks") {
                push(&["--clock", &clock]);
            }
            for setting in pairs(arguments, "set") {
                push(&["--set", &setting]);
            }
            if let Some(reset) = string(arguments, "reset") {
                push(&["--reset", &reset]);
            }
            push(&[
                "--cycles",
                &number(arguments, "cycles").unwrap_or(1000).to_string(),
            ]);
            for spec in strings(arguments, "breakpoints") {
                push(&["--break", &spec]);
            }
            for signal in strings(arguments, "watch") {
                push(&["--watch", &signal]);
            }
            if arguments.get("zero").and_then(Value::as_bool) == Some(true) {
                push(&["--zero"]);
            }
        }
        "flow_runs" => {
            push(&["flow", "runs"]);
            for key in ["design", "status", "name"] {
                if let Some(value) = string(arguments, key) {
                    push(&[&format!("--{key}"), &value]);
                }
            }
            if let Some(limit) = number(arguments, "limit") {
                push(&["--limit", &limit.to_string()]);
            }
        }
        "flow_slow" => {
            push(&["flow", "slow", &needed(arguments, "id")?]);
            if let Some(corner) = string(arguments, "corner") {
                push(&["--corner", &corner]);
            }
            if arguments.get("every").and_then(Value::as_bool) == Some(true) {
                push(&["--every"]);
            }
        }
        "flow_files" => {
            push(&["flow", "files", &needed(arguments, "id")?]);
            if let Some(prefix) = string(arguments, "prefix") {
                push(&["--prefix", &prefix]);
            }
        }
        "flow_variables" => {
            push(&["flow", "variables"]);
            if let Some(matching) = string(arguments, "matching") {
                push(&[&matching]);
            }
        }
        "flow_stop" => push(&["flow", "stop", &needed(arguments, "id")?]),
        _ => return served(name, arguments),
    }
    creda(&args)
}

/// The tools that ask the server here, not through a command: a
/// command would follow a run to its end, hours away.
fn served(name: &str, arguments: &Value) -> Result<String, String> {
    let server = creda_flow::Server::from_env();
    match name {
        "flow_status" => {
            let status = server.status(&needed(arguments, "id")?)?;
            let answer = json!({
                "id": status.id,
                "status": status.status,
                "design": status.design_name,
                "name": status.name,
                "pdk": status.pdk,
                "runtime_s": status.runtime_s,
                "error": status.error,
                "summary": creda_flow::summary_rows(&status.metrics),
                "not_clean": creda_flow::clean(&status.metrics),
                "metrics": status.metrics,
            });
            serde_json::to_string_pretty(&answer).map_err(|error| error.to_string())
        }
        "flow_log" => {
            let id = needed(arguments, "id")?;
            let bytes = server.file(&id, "flow.log")?;
            let text = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = text.lines().collect();
            let wanted = number(arguments, "lines").unwrap_or(200) as usize;
            Ok(lines[lines.len().saturating_sub(wanted)..].join("\n"))
        }
        "flow_read" => {
            let id = needed(arguments, "id")?;
            let path = needed(arguments, "path")?;
            let bytes = server.file(&id, &path)?;
            let most = number(arguments, "max_bytes").unwrap_or(100_000) as usize;
            let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(most)]).into_owned();
            if bytes.len() > most {
                text.push_str(&format!("\n… cut at {most} of {} bytes", bytes.len()));
            }
            Ok(text)
        }
        "flow_again" => {
            let from = needed(arguments, "id")?;
            let mut config = Map::new();
            if let Some(set) = arguments.get("set").and_then(Value::as_object) {
                config.extend(set.clone());
            }
            for key in strings(arguments, "unset") {
                config.insert(key, Value::Null);
            }
            let mut body = json!({"config": config});
            if let Some(name) = string(arguments, "name") {
                body["name"] = Value::from(name);
            }
            let id = server.again(&from, &body)?;
            Ok(format!(
                "run {id}: run {from} again, sent; follow it with flow_status {id}"
            ))
        }
        "flow_submit" => {
            let request = crate::flow::Request {
                job_file: Some(needed(arguments, "job")?.into()),
                files: Vec::new(),
                top: None,
                set: pairs(arguments, "set"),
                pdk: None,
                name: string(arguments, "name"),
                timeout: None,
            };
            let job = crate::flow::job_of(&request)?;
            let id = server.submit(&job)?;
            Ok(format!(
                "run {id}: {} sent; follow it with flow_status {id}",
                job.design_name
            ))
        }
        _ => Err(format!("no tool `{name}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(message: Value, allow_runs: bool) -> Value {
        answer(&message, allow_runs).unwrap()
    }

    #[test]
    fn it_says_what_it_is_and_lists_its_tools() {
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}}),
            false,
        );
        assert_eq!(said["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(said["result"]["serverInfo"]["name"], "creda");
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
            false,
        );
        assert_eq!(said["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(
            answer(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                false
            ),
            None
        );

        let names = |allow| -> Vec<String> {
            ask(
                json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
                allow,
            )["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|tool| tool["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let reading = names(false);
        assert!(
            reading.contains(&"run_project".to_owned())
                && reading.contains(&"flow_slow".to_owned())
        );
        assert!(!reading.contains(&"flow_again".to_owned()));
        assert!(names(true).contains(&"flow_again".to_owned()));
    }

    #[test]
    fn what_it_will_not_do_it_says() {
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "flow_stop", "arguments": {"id": "abc"}}}),
            false,
        );
        assert_eq!(said["result"]["isError"], true);
        assert!(
            said["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("--allow-runs")
        );
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "nothing"}}),
            false,
        );
        assert_eq!(said["error"]["code"], -32602);
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 6, "method": "nothing"}),
            false,
        );
        assert_eq!(said["error"]["code"], -32601);
        let said = ask(
            json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "check_project", "arguments": {}}}),
            false,
        );
        assert_eq!(said["result"]["content"][0]["text"], "`project` is needed");
    }

    #[test]
    fn long_text_is_cut_and_said_to_be() {
        let said = said("é".repeat(MOST), false);
        let text = said["content"][0]["text"].as_str().unwrap();
        assert!(text.ends_with("… cut here: there is more"));
        assert!(text.len() < MOST + 40);
    }
}
