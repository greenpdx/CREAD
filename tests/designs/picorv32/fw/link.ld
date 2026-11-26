/* Everything in one block of RAM starting at address 0, the reset vector. */
ENTRY(_start)
SECTIONS
{
    . = 0;
    .text : { *(.text*) *(.rodata*) *(.data*) *(.bss*) }
    /DISCARD/ : { *(.comment) *(.riscv.attributes) *(.note*) }
}
