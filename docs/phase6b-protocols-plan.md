# Phase 6b: the protocol stacks

The library's `uart_rx`, `spi_master`, `i2c_write` and `can_stuff` of phase 6 are the
controllers of a protocol, not the whole of it. This phase makes each whole: a UART that
receives and sends with its bits sampled in their middle, SPI masters and slaves in every
mode, I2C masters and slaves that read and write, and a full CAN controller.

Each is drawn as the rest of the library is: state machines for what decides, and blocks
and modules of the library for the data around them, a counter, a shift register, a CRC.
Each has Verilog of its own in `tests/designs/everything`, written as Verilog commonly is,
and is checked against it under Icarus on every port. And each is checked talking to
itself: a UART's sender to its receiver, an SPI master to a slave, an I2C master to a
slave, CAN controllers to each other on one bus.

Status: P1 done; P2 to P4 not started.

## A line that is shared

I2C's two lines and the CAN bus are each shared: any device may pull one low, and with
none pulling it, it is high. A chip reaches such a line through a pad with an input, an
output and an output enable; inside the chip nothing is shared. So each device here has,
for each such line, an input of the line as it is (`sda_in`) and an output that pulls it
low (`sda_low`). Where devices are put together, the line is the NOR of what pulls it:
the wired AND of a line with a pull-up, as `tests/designs` puts it in Verilog.

## Milestones

| | What | Checked by |
| --- | --- | --- |
| P1 | **UART.** A receiver that samples each bit in its middle, by 16 ticks a bit from a baud divider of its own, with the start bit checked at its middle; 8 data bits, an optional parity bit, even or odd, one or two stop bits; framing, parity and overrun errors. A sender of the same frames, with busy and done. The library's `uart_rx` of phase 6 is replaced. | Each against its Verilog under Icarus; the sender into the receiver, every byte, every setting; the receiver given frames with errors and a clock a few percent off, and finding the byte or the error |
| P2 | **SPI.** A master and a slave, in each of the four modes (`CPOL`, `CPHA`), the master's clock divided by a setting, its chip select held across as many bytes as asked; most or least significant bit first. | Against Verilog; the master into the slave in every mode, both ways at once, bytes at random |
| P3 | **I2C.** A master that writes and reads bytes, with a start, a repeated start, the address and the read bit, the acknowledge each way, and a stop; it waits while a slave holds the clock low. A slave with an address of seven bits, that acknowledges its own and is written to and read from a register file. | Against Verilog; master and slave on one line: writes, reads, a repeated start, an address that is no one's (not acknowledged), and a slave that stretches the clock |
| P4 | **CAN.** A controller of CAN 2.0: the timing of a bit (a prescaler, the segments, the sample point and resynchronisation by the jump width); frames sent and received, standard and extended identifiers, data and remote; arbitration, and losing it; bit stuffing; the CRC of 15 bits; the acknowledge; error frames, active and passive, the error counters sending and receiving, error passive and bus off, and recovery from bus off. In parts, each checked before the next: P4a the bit timing, P4b frames sent and received on a bus alone, P4c arbitration between controllers, P4d errors and their counting. | Against Verilog; two and three controllers on one bus: frames each way, arbitration won and lost and the loser sending after, every kind of error made on purpose (a bit flipped on the bus, a stuff error, a bad CRC, no acknowledge), and the counters, error passive and bus off as the standard has them |

Each milestone ends with deliberate breaks, `cargo xtask ci`, and a commit.

## What it takes of the editor

- A state machine has no data of its own, so the counters, shift registers and CRCs are
  around it in a schematic. A CRC of 15 bits is XORs and a register, or a module of the
  library of its own; it is drawn, not a block.
- Settings such as a baud divider or the CAN segments are parameters of the module, so
  that one module serves every setting.

## P1: done, the UART

`uart_rx` and `uart_tx`, each a state machine (`uart_rx_control`, `uart_tx_control`) and the
data around it: a divider of the clock to 16 ticks a bit (`DIVIDER` cycles each), a count
of ticks and of bits, a shift register, the parity. `PARITY` is 0 for none, 1 even, 2 odd;
`STOP` is 1 or 2. The machines read the counts as conditions, `tick && ticks == 15`, so
the drawing has no comparators for them.

The receiver takes the line through two registers reset to 1, its idle: without the reset
the line is unknown for two cycles after power-up, where Verilog's `if` takes unknown for
false and CReda keeps it unknown; reset, both are known. It checks the start bit at its
middle (the eighth tick) and samples each bit sixteen ticks on. `data` holds a byte and
`avail` says so until `read`; `ready` is 1 for the first cycle the byte is there; and
`frame_err`, `parity_err` and `overrun` say what went wrong.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top, the sender into the receiver, the line flipped now and then | `cargo xtask library`: 294 signals |
| The sender into the receiver at twelve settings (divider 1 and 3, each parity, one and two stop bits): 520 frames, every byte at one setting, each received as sent, every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| The receiver's clock 3% slow, still right; a data bit flipped, a parity error; the stop bit flipped, a framing error; bytes not read, overruns | the same |

The checks against Icarus run a top of library modules and the same as Verilog, cycle by
cycle, from one stimulus (`run` in `protocols.rs`), for the protocols to come.

Deliberate breaks: 10, each caught.
