# LibreLane server: client guide

How a client (CReda, scripts, curl) talks to the LibreLane server.

## Connecting

| From | Base URL |
|---|---|
| Incus containers (e.g. `rustvue`) | `http://192.0.2.10:8080` |
| LAN | `http://198.51.100.7:8080` |

The current testing setup is plain HTTP with no auth, and CORS allows any origin. All of this is set in `.env` (see [Server settings](#server-settings)).

Health check: `GET /healthz` returns `{"ok": true}`.

## Endpoints at a glance

| Method and path | Purpose |
|---|---|
| `POST /api/runs` | Submit a run |
| `GET /api/runs` | List stored runs, with filters and paging |
| `GET /api/runs/{id}` | One run's status, metrics and timing |
| `GET /api/runs/{id}/log` | Live log (Server-Sent Events) |
| `GET /api/runs/{id}/files` | List every file in the run |
| `GET /api/runs/{id}/files/{path}` | Download one file |
| `GET /api/runs/{id}/reports` | List the timing and runtime reports |
| `GET /api/runs/{id}/reports/{path}` | Get one report as text |
| `GET /api/runs/{id}/outputs` | Paths of the key result files (netlist, GDS, SDF per corner, ...) |
| `GET /api/runs/{id}/netlist` | Final gate-level Verilog |
| `GET /api/runs/{id}/sdf` | SDF for a chosen corner (default nominal, typical) |
| `GET /api/runs/{id}/archive` | Results as `.tar.gz` |
| `DELETE /api/runs/{id}` | Delete a finished run |
| `GET /api/storage` | Run count and disk usage |

`/api/jobs/...` is an alias for `/api/runs/...` and behaves exactly the same, so older clients keep working.

## Submit a run

`POST /api/runs` with `Content-Type: application/json`:

```json
{
  "design_name": "top",
  "name": "adder4, 100um die",
  "files": { "adder4.v": "module top(...); ... endmodule" },
  "config": { "FP_SIZING": "absolute", "DIE_AREA": [0, 0, 100, 100], "CLOCK_PERIOD": 10 },
  "pdk": "sky130A"
}
```

- `design_name` is the top module.
- `name` is optional: a label of up to 100 characters to help people find the run later. It's searchable.
- `files` maps flat file names to their contents. Allowed types are `.v .sv .vh .svh .sdc .cfg`, with no paths.
- `config` takes LibreLane config keys. The server fills in `DESIGN_NAME` and `VERILOG_FILES`, so don't send them. `CLOCK_PORT` defaults to null, which suits combinational designs; set it for clocked ones. Values may not use absolute paths or `..`.
- `pdk` is optional and defaults to `sky130A`.

The response is `201` with the new run's status, including its `id` (12 hex characters). Validation errors return `400` with `{"error": "..."}`, and a body over 5 MB returns `413`.

## Stored runs

Every run is kept on the server until someone deletes it, including failed runs. A run takes about 50 MB.

`GET /api/runs` lists runs, newest first, as an array of run status objects (see below). Filters, all optional and combinable:

| Query | Matches |
|---|---|
| `design=top` | `design_name` exactly |
| `user=savages` | `submitted_by` exactly (`anonymous` while auth is off) |
| `status=succeeded` | `queued`, `running`, `succeeded` or `failed` |
| `name=adder` | `name` contains the text, case-insensitive |
| `limit=20&offset=40` | Paging; `limit` defaults to 100, max 1000 |

The `X-Total-Count` response header gives the number of matching runs before paging.

Example: `GET /api/runs?design=top&status=succeeded&limit=10`

To compare runs, fetch each one's status, or the same report or file from each run.

## Run status

`GET /api/runs/{id}`

| Field | Meaning |
|---|---|
| `id`, `design_name`, `name`, `pdk` | As submitted |
| `status` | `queued` → `running` → `succeeded` or `failed` |
| `submitted_by` | Token name, or `anonymous` while auth is off |
| `created`, `started`, `finished` | Unix times |
| `runtime_s` | Total LibreLane step time in seconds |
| `size_bytes` | Disk space the run uses |
| `metrics` | On success: DRC counts (router, Magic, KLayout), LVS errors, antenna violations, setup and hold slack, area, power |
| `timing` | On success: worst case over all corners (`setup_ws`, `setup_tns`, `setup_vio`, `hold_ws`, `hold_tns`, `hold_vio`; slack in ns), plus the same per corner under `corners`, for example `corners["max_ss_100C_1v60"].setup_ws` |
| `error`, `returncode` | On failure |

## Live log

`GET /api/runs/{id}/log` is a Server-Sent Events stream. Use `new EventSource(url)`.

- Each log line arrives as a `message` event. Connecting to a finished run replays the whole log.
- At the end there's an `event: end` with data `[job succeeded]` or `[job failed]`. Close the EventSource when it arrives, or it will reconnect and replay the log.
- Comment lines (`: ping`) are sent every 15 seconds to keep the connection open.

## Files in a run

`GET /api/runs/{id}/files` lists every file in the run (about 1,200 for a small design) as `[{"path": "...", "size": n, "mtime": t}, ...]`, sorted by path. Add `?prefix=` to list one folder, for example `?prefix=project/runs/run/final/`.

`GET /api/runs/{id}/files/{path}` downloads one file. Text formats (`.v .rpt .log .lib .lef .def .spef .sdf .sdc .tcl .mag .spice` and others) come back as `text/plain` so a browser can show them, `.json` as `application/json` and `.png` as `image/png`. Anything else, such as `.gds` or `.odb`, comes back as a download.

Where things are inside a run:

| Path | Contents |
|---|---|
| `job.json`, `status.json` | The submitted request and the run status |
| `flow.log` | The full LibreLane log |
| `reports/...` | Timing and runtime reports (also at `/reports`, see below) |
| `archive.tar.gz` | The results archive |
| `project/src/` | The submitted source files |
| `project/config.json` | The LibreLane config actually used |
| `project/runs/run/final/` | Final outputs: `gds/top.gds`, `nl/top.nl.v`, `def/`, `lef/`, `lib/`, `spef/`, `sdf/`, `metrics.json`, `render/top.png` |
| `project/runs/run/NN-<step>/` | Each LibreLane step's inputs, outputs and logs, numbered in order, for example `06-yosys-synthesis/`, `44-openroad-detailedrouting/`, `70-netgen-lvs/` |
| `project/runs/run/warning.log`, `error.log` | LibreLane's warnings and errors |

## Final outputs

These need a run that `succeeded`; otherwise they return `409` (still queued or running) or `404` (failed).

**`GET /api/runs/{id}/outputs`** returns the paths of the key result files, for use with `/files/{path}`:

```json
{
  "netlist": "project/runs/run/final/nl/top.nl.v",
  "powered_netlist": "project/runs/run/final/pnl/top.pnl.v",
  "gds": "...", "def": "...", "lef": "...", "odb": "...", "sdc": "...",
  "metrics": "...", "render": "project/runs/run/final/render/top.png",
  "sdf": [{"corner": "nom_tt_025C_1v80", "rc": "nom", "process": "tt",
           "temp_c": 25, "voltage": 1.8, "path": "..."}, ...],
  "lib": [ same shape as sdf ],
  "spef": [{"rc": "nom", "path": "..."}, ...]
}
```

**`GET /api/runs/{id}/netlist`** returns the final gate-level Verilog (`final/nl/<design>.nl.v`) as text. Add `?powered=true` for the version with power pins (`final/pnl/<design>.pnl.v`).

**`GET /api/runs/{id}/sdf`** returns the SDF timing annotation for one corner, as a download named like `top__nom_tt_025C_1v80.sdf`. Choose the corner with:

| Query | Values | Default |
|---|---|---|
| `rc` | `nom` / `nominal`, `min` / `minimum`, `max` / `maximum` (interconnect RC) | `nom` |
| `process` | `tt` / `typical`, `ss` / `slow`, `ff` / `fast` | `tt` |
| `corner` | A full corner name, which overrides `rc` and `process`, for example `max_ss_100C_1v60` | |

So `GET /api/runs/{id}/sdf` alone gives nominal, typical (25 °C, 1.80 V), which suits simulation. An unknown corner returns `404` with the list of `available` corners.

## Reports

Each run gets a `reports/` folder. It's in the archive and can also be fetched one file at a time:

- `GET /api/runs/{id}/reports` lists the files.
- `GET /api/runs/{id}/reports/{path}` returns one as `text/plain`.

| Path | Contents | OpenLane 1 equivalent |
|---|---|---|
| `synthesis/stat.rpt` | Yosys cell counts and area after synthesis (`stat.json` is the same as JSON) | `synthesis/1-synthesis.AREA_0.stat.rpt` |
| `synthesis/power.rpt` | Power of the synthesized netlist, nominal typical corner, before placement | `synthesis/1-synthesis.power.rpt` |
| `synthesis/chk.rpt` | Yosys design checks | `synthesis/1-synthesis.chk.rpt` |
| `floorplan/core_area.rpt` | Die and core bounding boxes and areas, utilization, rows, sites, I/O count | `floorplan/3-initial_fp_core_area.rpt` |
| `signoff/multi_corner_sta.summary.rpt` | Post-route timing table for all corners (same as `timing/summary.rpt`) | `signoff/29-sta-rcx_nom/multi_corner_sta.summary.rpt` |

| Path | Contents |
|---|---|
| `timing/summary.rpt` | Post-route static timing table: setup and hold worst slack, TNS and violation counts, per corner |
| `timing/<corner>/max.rpt` | Worst setup paths, cell by cell |
| `timing/<corner>/min.rpt` | Worst hold paths |
| `timing/<corner>/checks.rpt`, `violator_list.rpt` | Timing checks and any violating paths |
| `timing/<corner>/power.rpt`, `skew.*.rpt`, `clock.rpt` | Power, clock skew and clock reports |
| `timing/<corner>/ws.*.rpt`, `wns.*.rpt`, `tns.*.rpt` | Single-number slack reports |
| `timing_prepnr/...` | The same reports before placement, from synthesis only (3 nominal corners) |
| `runtime.txt` | Seconds per LibreLane step, the total, and the 5 slowest steps |
| `warning.log`, `error.log` | LibreLane's warnings and errors |

Corners are named `<rc>_<process>_<temp>_<voltage>`, for example `max_ss_100C_1v60` (worst RC, slow-slow, 100 °C, 1.60 V), which is normally the setup-critical corner. `tt` is typical, `ff` is fast-fast.

Designs without a clock (`CLOCK_PORT` null) are timed against a virtual clock with `CLOCK_PERIOD`, from inputs to outputs.

## Results archive

`GET /api/runs/{id}/archive` returns a `.tar.gz` file.

- On success it contains `final/` and `reports/`.
- If the run failed, it contains the partial `run/` folder and whatever `reports/` exist, for debugging.
- It returns `409` while the run is still queued or running.

## Delete and storage

- `DELETE /api/runs/{id}` removes a finished run and all its files. It returns `409` if the run is still queued or running.
- `GET /api/storage` returns `{"runs", "by_status", "runs_bytes", "disk_free_bytes", "disk_total_bytes"}`.

## Timing

A design the size of the 4-bit adder takes about 30 seconds. Runs execute one at a time by default (`WORKERS` in `.env`), with a 1-hour limit per run (`JOB_TIMEOUT`). Others wait as `queued`.

## Browsers and COEP

The server sends CORS headers and `Cross-Origin-Resource-Policy: cross-origin`, so normal `fetch()` and `EventSource` calls work from a page served with COOP and COEP. The `X-Total-Count` and `Content-Disposition` headers are readable from JavaScript.

## With auth and HTTPS on

- Use `https://`.
- Send `Authorization: Bearer <token>` on `fetch` calls. `EventSource` can't set headers, so add `?token=<token>` to the log URL. The same works for file links opened directly in the browser. The server strips the token before passing the request on and never logs it.
- Requests without a valid token get `401`.
- The server uses a self-signed certificate unless you supply your own. Browsers have to trust it: open the URL once and accept it, or install `certs/front.crt`. With curl, use `--cacert certs/front.crt`, or `-k` for quick tests.

## Quick test

From the `rustvue` container (copy `adder4_job.json` in first):

```sh
S=http://192.0.2.10:8080
curl -s -X POST -H 'Content-Type: application/json' --data @adder4_job.json $S/api/runs
curl -s "$S/api/runs?status=succeeded&limit=5"
curl -s "$S/api/runs/<id>/files?prefix=project/runs/run/final/"
curl -s "$S/api/runs/<id>/reports/timing/summary.rpt"
```

Or from the host: `~/run_adder4.sh http://198.51.100.7:8080 [token]`.

## Server settings

All settings are in `.env` next to `compose.yaml`. Apply changes with `docker compose up -d`.

| Setting | Values | Purpose |
|---|---|---|
| `FRONT_TLS` | `on` / `off` | HTTPS on port 8080 |
| `FRONT_TLS_SANS` | comma-separated names and IPs | Names in the generated self-signed cert. Delete `certs/front.*` after changing it so a new cert is made. |
| `FRONT_AUTH` | `token` / `none` | Require a token |
| `FRONT_TOKENS` | `name:token,name2:token2` | Accepted tokens; the name is recorded as `submitted_by` |
| `FRONT_CORS_ORIGINS` | origins, comma-separated, or `*` | Browser origins allowed to call the API. Empty means no CORS headers. |
| `WORKERS` | number | LibreLane runs executed at once |
| `JOB_TIMEOUT` | seconds | Time limit per run |

To use a real certificate, replace `certs/front.crt` and `certs/front.key` and restart.

When auth is back on, narrow `FRONT_CORS_ORIGINS` from `*` to CReda's actual address, for example `http://192.0.2.11:5173`.

## How it runs

One container, `librelane_server`, built from `ghcr.io/librelane/librelane:3.0.17`. `app/run.py` starts three separate processes:

| Process | Listens on | Job |
|---|---|---|
| `front.py` | `0.0.0.0:8080` (the only published port) | HTTPS, auth and CORS, then passes requests through to the back |
| `back.py` (admin) | `127.0.0.1:8081`, inside the container only | Run storage and API; never runs LibreLane |
| `worker.py` | none | Runs each queued run as its own `librelane` process |

The back server and the worker share only the `jobs/` folder, which holds one folder per run (see [Files in a run](#files-in-a-run)). The PDK is read from `~/.ciel`.

If any process exits, the container exits and Docker restarts it. Any run that was in progress is then marked as failed. On startup the worker also adds reports, timing and sizes to runs stored by older versions.
