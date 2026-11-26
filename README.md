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
cargo xtask ci            format, lint, test, WASM build, all references
cargo xtask ref <design>  build the reference for one design into target/ref/<design>
cargo xtask ref           build every reference
```

## Requirements

Rust (pinned in `rust-toolchain.toml`), Yosys 0.52, Icarus Verilog 12, and for
test firmware `gcc-riscv64-unknown-elf`. The `rustvue` container has all of
them.
