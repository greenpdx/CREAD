# LibreLane server: client guide

How a client (CReda, scripts, curl) talks to the LibreLane server.

## Connecting

The addresses here are examples. CReda takes the real one from `.env` at its repository's root (see `.env.example`).

| From | Base URL |
|---|---|
| Incus containers (e.g. `rustvue`) | `https://192.0.2.10:8080` |
| LAN | `https://198.51.100.7:8080` |

The server speaks HTTPS, with a self-signed certificate unless given its own: `creda flow` trusts it when `CREDA_FLOW_CA` names a copy of it, and a browser once it is accepted. All of this is set in `.env` (see [Server settings](#server-settings)).

## Endpoints

| Method and path | Purpose |
|---|---|
| `POST /api/runs` | Submit a run |
| `GET /api/runs` | List runs (`?design= ?user= ?status= ?name= ?limit= ?offset=`) |
| `GET /api/runs/{id}` | Run status, metrics and timing |
| `GET /api/runs/{id}/log` | Live log (Server-Sent Events) |
| `GET /api/runs/{id}/files` | List every file in the run (`?prefix=`) |
| `GET /api/runs/{id}/files/{path}` | Read one file |
| `POST /api/runs/{id}/files` | Read several files in one request |
| `GET /api/runs/{id}/outputs` | Paths of the key result files |
| `GET /api/runs/{id}/netlist` | Final gate-level Verilog (`?powered=true`) |
| `GET /api/runs/{id}/sdf` | SDF for a chosen corner (default nominal, typical) |
| `DELETE /api/runs/{id}` | Delete a finished run |
| `POST /api/runs/{id}/stop` | Stop a queued or running run |
| `POST /api/runs/{id}/again` | Run a run's job again, its settings changed |
| `GET /api/variables` | LibreLane's settings, with types, defaults and descriptions |

`/api/jobs/...` is an alias for `/api/runs/...` and behaves exactly the same, so older clients keep working.

Errors come back as JSON `{"error": "..."}` with a `4xx` status.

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
- `timeout_s` is optional: how long the run may take, in seconds, from 60 up to the server's `MAX_JOB_TIMEOUT`. Without it the server's `JOB_TIMEOUT` applies.

A setting may point into the PDK with `pdk_dir::`, as LibreLane allows. For example, a sky130 SRAM macro the PDK ships needs no files sent: `"gds": ["pdk_dir::libs.ref/sky130_sram_macros/gds/sky130_sram_2kbyte_1rw1r_32x512_8.gds"]`.

The response is `201` with the new run's status, including its `id` (12 hex characters). Validation errors return `400`, and a body over 5 MB returns `413`.

## List runs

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

## Files

Everything a run produces, including reports and the results archive, is read through these three calls.

**`GET /api/runs/{id}/files`** lists every file in the run (about 1,200 for a small design) as `[{"path": "...", "size": n, "mtime": t}, ...]`, sorted by path. Add `?prefix=` to list one folder, for example `?prefix=reports/` or `?prefix=project/runs/run/final/`.

**`GET /api/runs/{id}/files/{path}`** reads one file. Text formats (`.v .rpt .log .lib .lef .def .spef .sdf .sdc .tcl .mag .spice` and others) come back as `text/plain` so a browser can show them, `.json` as `application/json` and `.png` as `image/png`. Anything else, such as `.gds`, `.odb` or `.tar.gz`, comes back as a download.

**`POST /api/runs/{id}/files`** reads several files in one request. Send:

```json
{ "paths": ["reports/synthesis/stat.rpt", "project/runs/run/final/nl/top.nl.v", "project/runs/run/final/render/top.png"] }
```

The response is an array in the same order:

```json
[
  { "path": "reports/synthesis/stat.rpt", "size": 840, "encoding": "utf-8", "content": "..." },
  { "path": "project/runs/run/final/render/top.png", "size": 107536, "encoding": "base64", "content": "iVBOR..." },
  { "path": "nope.txt", "error": "no such file" }
]
```

- Text files come back as `utf-8`, and anything else as `base64`.
- A path that can't be read gets an `error` entry, and the other files are still returned.
- The limits are 200 paths and 50 MB per request. Files past the size limit get an `error` entry; fetch those one at a time with `GET`.

### Where things are inside a run

| Path | Contents |
|---|---|
| `job.json`, `status.json` | The submitted request and the run status |
| `flow.log` | The full LibreLane log |
| `archive.tar.gz` | Results archive: `final/` and `reports/` on success, or the partial `run/` and `reports/` on failure |
| `reports/` | Reports gathered from the run (see below) |
| `project/src/` | The submitted source files |
| `project/config.json` | The LibreLane config actually used |
| `project/runs/run/final/` | Final outputs: `gds/`, `nl/`, `pnl/`, `def/`, `lef/`, `lib/`, `spef/`, `sdf/`, `sdc/`, `odb/`, `metrics.json`, `render/top.png` |
| `project/runs/run/NN-<step>/` | Each LibreLane step's inputs, outputs and logs, numbered in order, for example `06-yosys-synthesis/`, `44-openroad-detailedrouting/`, `70-netgen-lvs/` |

### Reports

| Path | Contents | OpenLane 1 equivalent |
|---|---|---|
| `reports/synthesis/stat.rpt` | Yosys cell counts and area after synthesis (`stat.json` is the same as JSON) | `synthesis/1-synthesis.AREA_0.stat.rpt` |
| `reports/synthesis/power.rpt` | Power of the synthesized netlist, nominal typical corner, before placement | `synthesis/1-synthesis.power.rpt` |
| `reports/synthesis/chk.rpt` | Yosys design checks | `synthesis/1-synthesis.chk.rpt` |
| `reports/floorplan/core_area.rpt` | Die and core bounding boxes and areas, utilization, rows, sites, I/O count | `floorplan/3-initial_fp_core_area.rpt` |
| `reports/signoff/multi_corner_sta.summary.rpt` | Post-route timing table for all corners | `signoff/29-sta-rcx_nom/multi_corner_sta.summary.rpt` |
| `reports/timing/summary.rpt` | Same post-route timing table | |
| `reports/timing/<corner>/max.rpt`, `min.rpt` | Worst setup and hold paths, cell by cell | |
| `reports/timing/<corner>/checks.rpt`, `violator_list.rpt` | Timing checks and any violating paths | |
| `reports/timing/<corner>/power.rpt`, `skew.*.rpt`, `clock.rpt` | Power, clock skew and clock reports | |
| `reports/timing/<corner>/ws.*.rpt`, `wns.*.rpt`, `tns.*.rpt` | Single-number slack reports | |
| `reports/timing_prepnr/...` | The same timing reports before placement (3 nominal corners) | |
| `reports/runtime.txt` | Seconds per LibreLane step, the total, and the 5 slowest steps | |
| `reports/warning.log`, `error.log` | LibreLane's warnings and errors | |

Corners are named `<rc>_<process>_<temp>_<voltage>`, for example `max_ss_100C_1v60` (worst RC, slow-slow, 100 °C, 1.60 V), which is normally the setup-critical corner. `tt` is typical, `ff` is fast-fast. Designs without a clock (`CLOCK_PORT` null) are timed against a virtual clock with `CLOCK_PERIOD`, from inputs to outputs.

## Shortcuts to final outputs

These save the client from building paths itself. They need a run that `succeeded`; otherwise they return `409` (still queued or running) or `404` (failed).

**`GET /api/runs/{id}/outputs`** returns the paths of the key result files, for use with `/files`:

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

**`GET /api/runs/{id}/netlist`** returns the final gate-level Verilog as text, whatever the design is called. Add `?powered=true` for the version with power pins.

**`GET /api/runs/{id}/sdf`** returns the SDF for one corner, as a download named like `top__nom_tt_025C_1v80.sdf`:

| Query | Values | Default |
|---|---|---|
| `rc` | `nom` / `nominal`, `min` / `minimum`, `max` / `maximum` (interconnect RC) | `nom` |
| `process` | `tt` / `typical`, `ss` / `slow`, `ff` / `fast` | `tt` |
| `corner` | A full corner name, which overrides `rc` and `process`, for example `max_ss_100C_1v60` | |

So `GET /api/runs/{id}/sdf` alone gives nominal, typical (25 °C, 1.80 V), which suits simulation. An unknown corner returns `404` with the list of `available` corners.

## Stop

`POST /api/runs/{id}/stop`, with `{}` as its body. A queued run is let go before it runs: `200`, and it is `failed` with the error `stopped before it ran`. A running run has its LibreLane process group ended: `202` with `"stopping": true`, and it becomes `failed`, `stopped on request`, a moment later, its files so far kept. A run that has ended returns `409`.

## Run again

`POST /api/runs/{id}/again` makes a new run of a run's job: the same files and top, with changes.

```json
{
  "config": { "CLOCK_PERIOD": 40, "STA_CORNERS": ["nom_tt_025C_1v80"], "FP_CORE_UTIL": null },
  "name": "slower clock",
  "timeout_s": 14400
}
```

- `config` sets each setting given, and `null` takes one away. Settings not named are kept as they were.
- `name`, `pdk` and `timeout_s` replace the run's own, and `null` takes one away. Nothing else may be changed: send a new run for other files.

The response is `201` with the new run's status, which also names the run it was made from as `again_of`. The changed job is checked as a new run is.

## Settings

`GET /api/variables` lists every setting the server's LibreLane takes, read from it when the server's image was built. Each has its `name`, `type`, `default`, `units`, whether the PDK gives it (`pdk`), the `steps` of the flow that take it, and its `description`. A server built without the list answers `503`.

## Delete

`DELETE /api/runs/{id}` removes a finished run and all its files. It returns `409` if the run is still queued or running.

## Timing

A design the size of the 4-bit adder takes about 30 seconds. Runs execute one at a time by default (`WORKERS` in `.env`), with a 1-hour limit per run (`JOB_TIMEOUT`) unless the run asks for another, up to `MAX_JOB_TIMEOUT`. Others wait as `queued`.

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
S=https://192.0.2.10:8080
curl -s -X POST -H 'Content-Type: application/json' --data @adder4_job.json $S/api/runs
curl -s "$S/api/runs?status=succeeded&limit=5"
curl -s "$S/api/runs/<id>/files?prefix=reports/"
curl -s "$S/api/runs/<id>/files/reports/timing/summary.rpt"
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"paths":["reports/synthesis/stat.rpt","reports/floorplan/core_area.rpt"]}' \
  $S/api/runs/<id>/files
```

Or from the host: `~/run_adder4.sh https://198.51.100.7:8080 [token]`.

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
| `JOB_TIMEOUT` | seconds | Time limit per run that asks for none |
| `MAX_JOB_TIMEOUT` | seconds | The most a run may ask for (`timeout_s`); 24 hours by default |

To use a real certificate, replace `certs/front.crt` and `certs/front.key` and restart.

When auth is back on, narrow `FRONT_CORS_ORIGINS` from `*` to CReda's actual address, for example `http://192.0.2.11:5173`.

## How it runs

One container, `librelane_server`, built from `ghcr.io/librelane/librelane:3.0.17`. It runs one Rust program (axum): HTTPS, the token check and CORS in front of the API, and workers that run each queued run as its own `librelane` process group. The only published port is 8080. Runs are kept in `jobs/`, a folder each, and the PDK is in `/pdk`, fetched when the image is built. LibreLane's settings list, for `/api/variables`, is also made then.

If the server stops, Docker restarts it, and any run that was in progress is marked failed, `interrupted by restart`. On startup it also adds reports, timing and sizes to runs stored by older versions.
