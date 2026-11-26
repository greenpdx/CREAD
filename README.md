# CReda

A digital EDA tool in Rust: schematic capture, hybrid 4-state simulation and
Verilog output, sized for RISC-V class designs. See `docs/system-plan.md`.

Current work is phase 1, the cell simulation core: `docs/phase1-plan.md`.

## Layout

| Path | Contents |
| --- | --- |
| `crates/creda_core` | IR, 4-state values, elaboration |
| `crates/creda_hdl` | Yosys JSON reader, Verilog writers |
| `crates/creda_sim` | simulator |
| `crates/creda_wave` | signal history, VCD |
| `crates/creda_cli` | the `creda` binary |
| `xtask` | automation |
| `scripts/elab.ys` | the pinned Yosys elaboration passes |
| `tests/designs` | test designs with Icarus testbenches |

## Commands

```
cargo xtask ci              format, lint, test, WASM build, conformance, check every design
cargo xtask conform [cell]  check cell kernels against the Yosys models under Icarus
cargo xtask check <design>  build the reference, then check that creda loads it
cargo xtask ref <design>    build the reference into target/ref/<design>
cargo run -p creda_cli -- info target/ref/picorv32/design.json
```

Leaving out `<design>` runs `check` or `ref` on every design.

## Requirements

Rust (pinned in `rust-toolchain.toml`), Yosys 0.52, Icarus Verilog 12, and for
test firmware `gcc-riscv64-unknown-elf`. The `rustvue` container has all of
them.
