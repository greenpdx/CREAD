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

Status: done, P1 to P4.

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

## P2: done, SPI

`spi_master` and `spi_slave`, each a state machine (`spi_master_control`,
`spi_slave_control`) and the same data around it (`word_path` of the generator): a byte
that loads from `data_in` and shifts a bit in at the end `LSB` says as a bit is sampled,
and a register of the bit out, loaded with the first bit and taking the next at each edge
that does not sample. So `CPHA` only says which edge does which: with `CPHA` 0 the
leading edge samples, with 1 the trailing. The phase 6 `spi_master`, mode 0 alone, and its
`spi_control` are gone.

The master counts sixteen halves of `sclk`, each `DIVIDER` cycles, and `sclk` is `cpol ^
halves[0]` while it runs. `last`, given with `start`, ends the transfer after that byte:
`cs_n` stays low a half and rises for a half more; without it `cs_n` stays low and the
master waits for the next `start`. `done` is the cycle after a byte, with `data_out` the
byte received.

The slave is on a clock of its own: `sclk`, `cs_n` and `mosi` each through two
registers, an edge of `sclk` seen by the register before. The master's half of `sclk` is
to be four of the slave's cycles or more. It takes the byte to send as `cs_n` falls and at
the first edge after a byte; `cs_n` rising forgets a byte broken off.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top: a master into a slave in mode 3, starts and bursts at random | `cargo xtask library`: 331 signals |
| The master into the slave in each of the four modes, either bit first, bursts of one to four bytes at random, and every byte each way in mode 0: 384 bytes each way, each read off `sclk`, `mosi` and `miso` alone as well as by the two, `cs_n` low once a burst and `sclk` at `CPOL` between, every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| The slave on a clock of half the master's, its edges between the master's, in the four modes | the same |
| The slave alone, its lines driven by the test: a byte broken off after three bits forgotten, the bytes after taken whole | the same |

Deliberate breaks: 14. Twelve were caught at once. A count of bits not cleared by `cs_n`
was missed, as no master broke a byte off; the test of the slave alone was added for it.
The slave's register of the last `sclk` reset to 0, not `CPOL`, makes no difference at the
ports (the edge it makes is while the slave is idle), and is caught by `cargo xtask
library`, which compares the slave's signals within.

## P3: done, I2C

`i2c_master` and `i2c_slave`, each a state machine (`i2c_master_control`,
`i2c_slave_control`) and the data around it, each line reached as a pad is: `scl_low` and
`sda_low` pull it low, `scl_in` and `sda_in` read it back, each through two registers. Put
together, a line is the NOR of what pulls it. The phase 6 `i2c_write` and its
`i2c_control` are gone.

The master takes commands. `go` with `cmd_start` makes a start, repeated if the bus is
held; then `cmd_write` sends `data_in` and reads the acknowledge into `nack`, or
`cmd_read` takes a byte into `data_out` and acknowledges it unless `nack_in`; then
`cmd_stop` a stop. `done` comes once a command, as its last step ends. A bit is four
quarters of `DIVIDER` cycles, `scl` low, high, high, low: `sda` changes while `scl` is low
and is read at the end of the first high quarter, which waits while `scl` is held low.
Between commands the master holds `scl` low.

The slave, at `ADDRESS` of seven bits, is on a clock of its own: it sees a start or a stop
where `sda` changes while `scl` is high, and acts on the edges of `scl`; its `sda` comes
from a register, set and cleared at the falls of `scl`, so that it changes only while
`scl` is low. It has eight registers (the library's `register_file`): a write's first byte
sets the pointer, each byte after is stored at it and the pointer steps on; a read sends
from the pointer while the master acknowledges. An address that is not its own is not
acknowledged, and the rest ignored to the next start. After each acknowledge it holds
`scl` low for `STRETCH` cycles. A quarter of the master's bit is to be four of the
slave's cycles or more.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top: a master and a slave, commands at random, the slave's address in half the bytes | `cargo xtask library`: 411 signals |
| A master and two slaves on one bus, one holding `scl` low 20 cycles after each acknowledge: bytes written at a pointer and read back by a repeated start, an address that is no one's, the pointer from the last register to the first, rounds at random: 90 commands, each acknowledge and byte as it should be, every transfer read off `scl` and `sda` alone, `scl` high a quarter or more each time, every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| A slave on a clock of half the master's: 20 commands | the same |

The checks found a fault the two had alike: a byte with a stop gave `done` as the byte
ended and again as the stop did. `done` is now once a command.

Deliberate breaks: 16, fourteen caught at once. The start's clearing of the counts was
missed: it changed nothing, the quarters wrapping to 0 and the bits 0 already, and was
taken out of both. A start seen without `scl` high the cycle before was missed at the
ports, as no master changes `sda` as `scl` rises, and is caught by `cargo xtask library`.

## P4a: done, the timing of a CAN bit

`can_timing`, a state machine (`can_timing_control`) and the counts around it. A quantum is
`BRP` cycles; a bit is a sync quantum, `SEG1` quanta and `SEG2`, the bus sampled into
`value` where `SEG1` ends, with `sample` for that cycle. `rx` goes through two registers
and is looked at once a quantum; a fall is recessive (1) to dominant at a quantum.

- While `hard` is 1, the bus idle, a fall starts the bit again (hard synchronisation).
- Otherwise a fall resynchronises, once between two samples and only after a recessive
  sample. Late, in `SEG1`, it lengthens `SEG1` by how late it is, at most `SJW`. Early, in
  `SEG2`, it ends the bit there if `SJW` reaches it, the fall's quantum the next bit's sync;
  else `SEG2` is shortened by `SJW`.
- `tx` takes `tx_bit` as each bit starts, with `bit_start`, for the frames of P4b.

The machine does its own sums in its conditions (`count == seg1 - 1 + adj`, `seg2 - count
<= sjw`), so the drawing has no adders or comparators for them.

| Check | Where |
| --- | --- |
| Against its Verilog through the library's top, the bus changing at random | `cargo xtask library`: 439 signals |
| Frames of 90 stuffed bits, three to a run, from idle at random lengths, at four settings, the bus's bit off the node's by up to 2% either way (1% for a jump of one quantum in eight, which the standard's rule, `SJW` / 20 bits, gives 0.6%), the bits at random and in runs of five, edges as far apart as stuffing lets them be: each bit sampled once, with the bus's value, two cycles or more from an edge; at the bus's own rate, sampled in the quantum where `SEG1` ends; every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| 199 glitches, a dominant quantum or two just after the sample point of a recessive bit: each an edge early by more than `SJW` | the same |

Deliberate breaks: 14. The first test, at 1% and bits at random, caught eight: a node that
did not correct an early edge never drifted far enough to show it. The test was taken to
each setting's limit with runs of five; then early edges of more than `SJW`, which a bus
within tolerance never makes, needed the glitches. Thirteen are caught by the protocol
tests. Sampling a quantum early reads the same value wherever the bus is steady, and is
caught by `cargo xtask library`, which compares `value` with the Verilog's.

## P4b: done, CAN frames

`can_controller`: the timing of P4a, a state machine (`can_frame_control`) and the data
around it, with `can_crc`, the CRC of 15 bits, a module of the library drawn of XORs and a
register. A node follows the fields as it reads them off the bus, whether it sends or not:
the start of frame, the identifier, RTR (or SRR, IDE, the 18 bits more of an extended
identifier and its RTR), the reserved bits, the DLC, the data, the CRC and its delimiter,
the acknowledge and its delimiter, the end of frame and the intermission.

- A count of the bits alike: after five, from the start of frame to the CRC's end, the
  next is a stuff bit, sent the other way by the sender and skipped by all.
- The CRC takes every bit read; the sender sends its CRC field from the same register,
  which a receiver, taking those bits too, finds at zero if all is right.
- `send` takes a frame whole (`tx_id`, 11 bits standard or 29 extended, `tx_ext`,
  `tx_rtr`, `tx_dlc`, `tx_data` with its first byte in bits 63 to 56); it goes when the
  bus is idle, `busy` until `tx_done`, `acked` if a receiver acknowledged it.
- A receiver whose CRC is right acknowledges, dominant in the acknowledge slot, and gives
  the frame with `rx_valid`, the data the same way round.

A bit is acted on the cycle after it is sampled, as `value` holds it then; so `SEG2` is to
be two cycles or more, for the next bit to start after.

The checks found three faults the CReda and Verilog had alike, by reading the wires and
by a bench of the Verilog alone. The frame's machine acted on a bit in the cycle it was
sampled, before `value` held it. A sender resynchronised on its own edges, seen late
through its registers, lengthening its bits; the standard has it not do so on a late edge
while it sends dominant, and `can_timing` now has it so. And a frame with no data went to
the CRC through the data's state, a cycle late: with `SEG2` of two cycles the next bit
had begun, and the sender sent a bit of data for the CRC's first; it now goes to the CRC
from the DLC's last bit.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top: a controller sending to another, frames of any kind at random | `cargo xtask library`: 644 signals |
| Three controllers on one bus, two sending in turn: every DLC from 0 to 15, standard and extended, data and remote, and identifiers and data all one way, the most stuffed: 72 frames, each read off the bus alone (the stuff bits taken out and each the other way, the fields, the CRC worked out and compared, the delimiters, the acknowledge given, the end of frame), received at the other two, its sender done and acknowledged, every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| A frame with a bit of its data turned dominant on the bus: received by neither, not acknowledged, its sender done unacknowledged | the same |

Deliberate breaks: 16, fifteen caught at once. Acknowledging a frame whatever its CRC was
missed, as every frame came whole; the frame hit on the bus was added for it.

## P4c: done, arbitration

While it sends the identifier, RTR, SRR or IDE, a node that sends recessive and reads
dominant has lost to a frame before its own: it sends no more (`lost` for a cycle) and
takes the rest of the frame as any receiver does, acknowledging it and giving it with
`rx_valid`. Its own frame stays to send, and goes when the bus is idle again. Nodes that
start together start in step: one that sees another's start of frame while idle
synchronises to it, and starts its own there.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top: two controllers sending at random, of their own identifiers | `cargo xtask library`: 650 signals |
| Groups of frames sent at once by two or three nodes: identifiers apart at the first bit and at the last; three at once; data before remote of the same identifier; standard before extended of the same base (RTR before SRR, and IDE); extended apart in the last 18 bits and at RTR; groups of three at random: 35 frames in 14 groups, on the bus in the order of their arbitration bits (worked out by the test), each node receiving the others' in that order, each sender done once a frame and acknowledged, having lost once to each frame of its group before its own, every cycle the same as the Verilog under Icarus | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |

Deliberate breaks: 8, each caught.

## P4d: done, errors and their counting

Errors, each found where the standard has it, with `error` for a cycle and `err_code`:
a bit read other than the sender sent, outside arbitration and the acknowledge slot (1);
six bits alike where stuffing is (2); a fixed bit dominant, the CRC's delimiter, the
acknowledge's, the end of frame's first six (3); no acknowledge (4); the CRC wrong, said
after the acknowledge delimiter (5).

- An error flag follows, from the next bit: six bits dominant while error active,
  recessive while passive; then a wait for the bus recessive, the first bit of the
  delimiter, and seven more: eight in all. A dominant bit in the delimiter is a form error.
  A sender sends its frame again.
- The counts: a sender's error adds 8 to `tec`, but not for no acknowledge while passive; a
  receiver's adds 1 to `rec`, and 8 more if the bus is dominant just after its own flag. A
  frame sent takes 1 from `tec`; one received, 1 from `rec`, or brings it down to 127 if
  over. `rec` stops at 256 (263 at most, the 8).
- Over 127, either, the node is error passive (`passive`): its flag recessive, and after
  sending, eight bits more before it sends again. `tec` over 255, it is bus off
  (`bus_off`), sending nothing, until it has seen 128 times eleven bits recessive; then
  error active, both counts 0, and its frame goes.
- An overload: the last bit of the end of frame dominant, or either of the first two of the
  intermission. A flag of six bits dominant, from every node, and the same delimiter;
  nothing counted. The third bit of the intermission dominant is a start of frame.
- Not done: the counting of each eight dominant bits after an error flag; the passive flag
  ends after six bits, not after six alike.

| Check | Where |
| --- | --- |
| Against their Verilog through the library's top: two controllers sending at random, a's counts out | `cargo xtask library`: 690 signals |
| A bit of the data hit at every node: a bit error at the sender, stuff errors at the others (its flag six alike), the frame sent again and received once, the counts 7, 0 and 0 | `creda_live/tests/protocols.rs`, in `cargo xtask blocks` |
| A bit hit at one receiver: a CRC error there, form errors at the others (its flag in their end of frame), the frame sent again, the counts 7, 0 and 8 (the receiver hit flagged first, and found the others' flags after its own) | the same |
| A sender alone: an acknowledge error each try, 8 more each, to 128; then error passive and no more, and eight bits more between tries; never bus off | the same |
| A sender reading the bus a bit late: a bit error each try, passive or not, 32 to bus off; sending nothing for 128 times eleven bits (11263 cycles); back with its counts 0, the fault gone, and its frame sent; the others brought from passive to 127 by it | the same |
| The sixth bit of the end of frame dominant at one receiver: a form error there and the frame its loss alone; at the others its flag an overload, no error, and the sender done | the same |
| The first bit of the intermission dominant at one receiver: overload flags from all, no error, the frame had once | the same |
| A receiver glitched 299 times: its count to 256 and no further, error passive, never bus off | the same |

The checks found two things missing, both added: overload frames, as a receiver's error flag
in the last bit of the end of frame ran on into the intermission, which the others took
for a start of frame; and the hits were first a cycle short of a receiver's sample point.

Deliberate breaks: 19. Fifteen at first; two missed, the sixth bit of the end of frame and
`rec` past 256, which no check reached, took the tests of them; two more for overloads, one
missed until the intermission's test.
