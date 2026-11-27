# Benchmark program for the PicoRV32 reference core.
#
# Reads a loop count from the input port at 0x10000004, then mixes
# arithmetic, shifts, a comparison and a load and store on a 16 word table
# into a checksum that many times. Writes the checksum to the output port
# at 0x10000000 and ends with ebreak, which traps.

    .section .text
    .globl _start
_start:
    li   x31, 0x10000000
    lw   x5, 4(x31)             # loop count
    la   x20, table
    li   x10, 0x12345678        # checksum
    li   x6, 0                  # loop index
1:  andi x7, x6, 15
    slli x7, x7, 2
    add  x8, x20, x7            # a table entry
    lw   x9, 0(x8)
    add  x9, x9, x10
    xor  x10, x10, x6
    slli x11, x10, 5            # rotate left by 5
    srli x12, x10, 27
    or   x10, x11, x12
    add  x10, x10, x9
    sw   x10, 0(x8)
    sltu x13, x9, x10
    add  x10, x10, x13
    addi x6, x6, 1
    bne  x6, x5, 1b
    sw   x10, 0(x31)
    ebreak

    .balign 4
table:
    .fill 16, 4, 0
