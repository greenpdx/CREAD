# RV32I instruction test for the PicoRV32 reference core.
#
# Every instruction of the base integer set is executed at least once and
# its result written to the output port at 0x10000000, where the testbench
# prints it. The expected values are in expect_rv32i.log. The program ends
# with ebreak, which traps.
#
# Generated once from a small model of the instruction set and then
# checked in; edit by hand from here on.

    .section .text
    .globl _start
_start:
    li   x31, 0x10000000
    li   x5, 0x87654321
    li   x6, 0x00000013
    li   x7, 0x7ffffff0

    # register with register
    add  x10, x5, x6
    sw   x10, 0(x31)
    add  x10, x7, x5
    sw   x10, 0(x31)
    sub  x10, x5, x6
    sw   x10, 0(x31)
    sub  x10, x7, x5
    sw   x10, 0(x31)
    sll  x10, x5, x6
    sw   x10, 0(x31)
    sll  x10, x7, x5
    sw   x10, 0(x31)
    slt  x10, x5, x6
    sw   x10, 0(x31)
    slt  x10, x7, x5
    sw   x10, 0(x31)
    sltu x10, x5, x6
    sw   x10, 0(x31)
    sltu x10, x7, x5
    sw   x10, 0(x31)
    xor  x10, x5, x6
    sw   x10, 0(x31)
    xor  x10, x7, x5
    sw   x10, 0(x31)
    srl  x10, x5, x6
    sw   x10, 0(x31)
    srl  x10, x7, x5
    sw   x10, 0(x31)
    sra  x10, x5, x6
    sw   x10, 0(x31)
    sra  x10, x7, x5
    sw   x10, 0(x31)
    or   x10, x5, x6
    sw   x10, 0(x31)
    or   x10, x7, x5
    sw   x10, 0(x31)
    and  x10, x5, x6
    sw   x10, 0(x31)
    and  x10, x7, x5
    sw   x10, 0(x31)
    # register with immediate
    addi  x10, x5, -5
    sw   x10, 0(x31)
    addi  x10, x7, 2047
    sw   x10, 0(x31)
    slti  x10, x5, -5
    sw   x10, 0(x31)
    slti  x10, x7, 2047
    sw   x10, 0(x31)
    sltiu x10, x5, -5
    sw   x10, 0(x31)
    sltiu x10, x7, 2047
    sw   x10, 0(x31)
    xori  x10, x5, -5
    sw   x10, 0(x31)
    xori  x10, x7, 2047
    sw   x10, 0(x31)
    ori   x10, x5, -5
    sw   x10, 0(x31)
    ori   x10, x7, 2047
    sw   x10, 0(x31)
    andi  x10, x5, -5
    sw   x10, 0(x31)
    andi  x10, x7, 2047
    sw   x10, 0(x31)
    slli  x10, x5, 7
    sw   x10, 0(x31)
    slli  x10, x7, 31
    sw   x10, 0(x31)
    srli  x10, x5, 7
    sw   x10, 0(x31)
    srli  x10, x7, 31
    sw   x10, 0(x31)
    srai  x10, x5, 7
    sw   x10, 0(x31)
    srai  x10, x7, 31
    sw   x10, 0(x31)
    # upper immediates
    lui  x10, 0xabcde
    sw   x10, 0(x31)
1:  auipc x10, 0x12345
    la   x11, 1b
    sub  x10, x10, x11
    sw   x10, 0(x31)
    # jumps: the skipped instruction must not run, and the link
    # register must hold the address after the jump
    li   x10, 1
    jal  x1, 3f
2:  li   x10, 0xbad
3:  la   x11, 2b
    sub  x12, x1, x11
    sw   x10, 0(x31)
    sw   x12, 0(x31)
    li   x10, 2
    la   x11, 5f
    jalr x1, 0(x11)
4:  li   x10, 0xbad
5:  la   x11, 4b
    sub  x12, x1, x11
    sw   x10, 0(x31)
    sw   x12, 0(x31)
    # branches: each is tried on a pair that takes it and one that does
    # not; x10 collects 1 and 2 for the fall-throughs
    li   x10, 0
    beq  x5, x6, 10f
    addi x10, x10, 1
10:
    beq  x6, x5, 11f
    addi x10, x10, 2
11:
    beq  x5, x5, 12f
    addi x10, x10, 4
12:
    sw   x10, 0(x31)
    li   x10, 0
    bne  x5, x6, 13f
    addi x10, x10, 1
13:
    bne  x6, x5, 14f
    addi x10, x10, 2
14:
    bne  x5, x5, 15f
    addi x10, x10, 4
15:
    sw   x10, 0(x31)
    li   x10, 0
    blt  x5, x6, 16f
    addi x10, x10, 1
16:
    blt  x6, x5, 17f
    addi x10, x10, 2
17:
    blt  x5, x5, 18f
    addi x10, x10, 4
18:
    sw   x10, 0(x31)
    li   x10, 0
    bge  x5, x6, 19f
    addi x10, x10, 1
19:
    bge  x6, x5, 20f
    addi x10, x10, 2
20:
    bge  x5, x5, 21f
    addi x10, x10, 4
21:
    sw   x10, 0(x31)
    li   x10, 0
    bltu x5, x6, 22f
    addi x10, x10, 1
22:
    bltu x6, x5, 23f
    addi x10, x10, 2
23:
    bltu x5, x5, 24f
    addi x10, x10, 4
24:
    sw   x10, 0(x31)
    li   x10, 0
    bgeu x5, x6, 25f
    addi x10, x10, 1
25:
    bgeu x6, x5, 26f
    addi x10, x10, 2
26:
    bgeu x5, x5, 27f
    addi x10, x10, 4
27:
    sw   x10, 0(x31)
    # loads and stores
    la   x20, data
    sw   x5, 0(x20)
    sw   x7, 4(x20)
    lw   x10, 0(x20)
    sw   x10, 0(x31)
    lb   x10, 0(x20)
    sw   x10, 0(x31)
    lb   x10, 3(x20)
    sw   x10, 0(x31)
    lbu  x10, 3(x20)
    sw   x10, 0(x31)
    lh   x10, 0(x20)
    sw   x10, 0(x31)
    lh   x10, 2(x20)
    sw   x10, 0(x31)
    lhu  x10, 2(x20)
    sw   x10, 0(x31)
    lw   x10, 4(x20)
    sw   x10, 0(x31)
    sb   x6, 1(x20)
    sh   x6, 6(x20)
    lw   x10, 0(x20)
    sw   x10, 0(x31)
    lw   x10, 4(x20)
    sw   x10, 0(x31)
    # a loop: the sum of 1 to 10
    li   x10, 0
    li   x11, 10
90: add  x10, x10, x11
    addi x11, x11, -1
    bnez x11, 90b
    sw   x10, 0(x31)
    # x0 stays zero
    li   x0, 123
    add  x10, x0, x0
    sw   x10, 0(x31)
    ebreak

    .balign 4
data:
    .word 0, 0
