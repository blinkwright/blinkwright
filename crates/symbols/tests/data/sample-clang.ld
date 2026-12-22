SECTIONS
{
    .vectors 0x08000000 : { KEEP(*(.vectors)) }
    .text 0x08000100 : { *(.text* .rodata*) }
    .data 0x20000000 : { *(.data*) }
    .bss : { *(.bss* COMMON) }
    /DISCARD/ : { *(.ARM.exidx*) }
}
