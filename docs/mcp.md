# creda as an MCP server

`creda mcp` serves creda's tools over the Model Context Protocol, on
standard input and output, one JSON-RPC message a line. Any MCP client
can start it and call them.

    creda mcp                 checking, simulating and reading runs
    creda mcp --allow-runs    and starting, running again and stopping runs

It reads the LibreLane server from `CREDA_FLOW_SERVER` and
`CREDA_FLOW_TOKEN`, from the environment or from `.env` in the folder it
is started in, as `creda flow` does.

## Tools

| Tool | What it does | As the command |
|---|---|---|
| `check_project` | the project well formed, and a circuit the simulator can run | `creda check` |
| `play` | a testbench or bench file played; what it printed, failed if it failed | `creda play` |
| `run_project` | clocks and inputs given, a reset held, cycles until a breakpoint comes true | `creda run` |
| `project_verilog` | the drawing written as Verilog | `creda verilog` |
| `flow_runs` | the server's runs, newest first | `creda flow runs` |
| `flow_status` | a run's status, its error, its metrics and its verdict | |
| `flow_log` | the last lines of a run's log | |
| `flow_slow` | why a run is slow, and what might help | `creda flow slow` |
| `flow_files` | a run's files | `creda flow files` |
| `flow_read` | one file of a run, as text | `creda flow get` |
| `flow_variables` | LibreLane's settings | `creda flow variables` |
| `flow_again` | a run run again, settings changed (`--allow-runs`) | `creda flow again`, not followed |
| `flow_submit` | a job file sent (`--allow-runs`) | `creda flow run --job`, not followed |
| `flow_stop` | a run stopped (`--allow-runs`) | `creda flow stop` |

A run on the server takes hours of its time, which is why starting one
is off unless asked for. `flow_again` and `flow_submit` give the new
run's ID at once and do not wait for it; `flow_status` follows it.

## Breakpoints

`run_project` takes breakpoints as `SIGNAL CONDITION`: the signal by its
way down from the top, as `u_chip.u_soc.u_core.w_PC`, then one of

    == V   != V   > V   < V   >= V   <= V   unknown   changes   rises   falls

with `V` decimal, hex (`0x1f`, `'h1f`) or binary (`0b101`, `'b101`).
A condition on the value stops the run on the cycle it comes to hold;
`rises` and `falls` are for one-bit signals. The same breakpoints stop a
run in the editor, at any speed.

    creda run rv_system --clock i_Clk=10 --reset i_Rst --cycles 200000 \
        --break "o_Boot_Done rises" --watch u_chip.u_soc.u_core.w_PC

## A client's configuration

Most clients take a server as a command and its arguments:

    {
      "mcpServers": {
        "creda": {
          "command": "/path/to/creda",
          "args": ["mcp"],
          "env": { "CREDA_FLOW_SERVER": "https://flow.example:8080" }
        }
      }
    }
