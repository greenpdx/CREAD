# LibreLane server: client guide

How a client (CReda, scripts, curl) talks to the LibreLane server.

## Connecting

| From | Base URL |
|---|---|
| Incus containers (e.g. `rustvue`) | `http://192.0.2.10:8080` |
| LAN | `http://198.51.100.7:8080` |

The current testing setup is plain HTTP with no auth, and CORS allows any origin. All of this is set in `.env` (see [Server settings](#server-settings)).

Health check: `GET /healthz` returns `{"ok": true}`.

## Submit a job

`POST /api/jobs` with `Content-Type: application/json`:

```json
{
  "design_name": "top",
  "files": { "adder4.v": "module top(...); ... endmodule" },
  "config": { "FP_SIZING": "absolute", "DIE_AREA": [0, 0, 100, 100], "CLOCK_PERIOD": 10 },
  "pdk": "sky130A"
}
```

- `design_name` is the top module.
- `files` maps flat file names to their contents. Allowed types are `.v .sv .vh .svh .sdc .cfg`, with no paths.
- `config` takes LibreLane config keys. The server fills in `DESIGN_NAME` and `VERILOG_FILES`, so don't send them. `CLOCK_PORT` defaults to null, which suits combinational designs; set it for clocked ones. Values may not use absolute paths or `..`.
- `pdk` is optional and defaults to `sky130A`.

The response is `201` with `{"id": "<12 hex>", "status": "queued", ...}`. Validation errors return `400` with `{"error": "..."}`, and a body over 5 MB returns `413`.

## Job status

`GET /api/jobs/{id}`

- `status` goes `queued` → `running` → `succeeded` or `failed`.
- On success it includes `metrics`: DRC counts (router, Magic, KLayout), LVS errors, antenna violations, setup and hold slack, area and power.
- On failure it includes `error`.
- It also has `created`, `started` and `finished` (Unix times) and `submitted_by`.

## Live log

`GET /api/jobs/{id}/log` is a Server-Sent Events stream. Use `new EventSource(url)`.

- Each log line arrives as a `message` event.
- At the end there's an `event: end` with data `[job succeeded]` or `[job failed]`. Close the EventSource when it arrives, or it will reconnect and replay the log.
- Comment lines (`: ping`) are sent every 15 seconds to keep the connection open.

## Results

`GET /api/jobs/{id}/archive` returns a `.tar.gz` file.

- On success it contains `final/`, including `final/gds/top.gds`, `final/nl/*.nl.v`, `final/metrics.json` and `final/render/top.png`.
- If the job failed, it contains the partial `run/` folder for debugging.
- It returns `409` while the job is still queued or running.

## Other calls

- `GET /api/jobs` lists all jobs, newest first.
- `DELETE /api/jobs/{id}` removes a finished job (`409` if it's still queued or running).

## Timing

A design the size of the 4-bit adder takes about 30 seconds. Jobs run one at a time by default (`WORKERS` in `.env`), with a 1-hour limit per job (`JOB_TIMEOUT`).

## Browsers and COEP

The server sends CORS headers and `Cross-Origin-Resource-Policy: cross-origin`, so normal `fetch()` and `EventSource` calls work from a page served with COOP and COEP.

## With auth and HTTPS on

- Use `https://`.
- Send `Authorization: Bearer <token>` on `fetch` calls. `EventSource` can't set headers, so add `?token=<token>` to the log URL. The server strips the token before passing the request on and never logs it.
- Requests without a valid token get `401`.
- The server uses a self-signed certificate unless you supply your own. Browsers have to trust it: open the URL once and accept it, or install `certs/front.crt`. With curl, use `--cacert certs/front.crt`, or `-k` for quick tests.

## Quick test

From the `rustvue` container (copy `adder4_job.json` in first):

```sh
curl -s -X POST -H 'Content-Type: application/json' \
  --data @adder4_job.json http://192.0.2.10:8080/api/jobs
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
| `WORKERS` | number | LibreLane jobs run at once |
| `JOB_TIMEOUT` | seconds | Time limit per job |

To use a real certificate, replace `certs/front.crt` and `certs/front.key` and restart.

When auth is back on, narrow `FRONT_CORS_ORIGINS` from `*` to CReda's actual address, for example `http://192.0.2.11:5173`.

## How it runs

One container, `librelane_server`, built from `ghcr.io/librelane/librelane:3.0.17`. `app/run.py` starts three separate processes:

| Process | Listens on | Job |
|---|---|---|
| `front.py` | `0.0.0.0:8080` (the only published port) | HTTPS, auth and CORS, then passes requests through to the back |
| `back.py` (admin) | `127.0.0.1:8081`, inside the container only | Job API; never runs LibreLane |
| `worker.py` | none | Runs each queued job as its own `librelane` process |

The back server and the worker share only the `jobs/` folder. Each job lives in `jobs/<id>/` with `job.json`, `status.json`, `flow.log`, `archive.tar.gz` and the LibreLane project. The PDK is read from `~/.ciel`.

If any process exits, the container exits and Docker restarts it. Any job that was running then gets marked as failed.
