/* Memory of the @CHIP@. ST's startup file uses the names that begin with _s and _e. */
ENTRY(Reset_Handler)

_estack = ORIGIN(RAM) + LENGTH(RAM);
/* The build fails if less than this is free. */
_Min_Heap_Size = @HEAP@;
_Min_Stack_Size = @STACK@;

MEMORY
{
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = @FLASH@K
    RAM   (rwx) : ORIGIN = @START@, LENGTH = @RAM@K
}

SECTIONS
{
    .isr_vector : { KEEP(*(.isr_vector)) . = ALIGN(4); } > FLASH
    .text : { *(.text*) *(.rodata*) *(.eh_frame*) . = ALIGN(4); } > FLASH
    .ARM.extab : { *(.ARM.extab*) . = ALIGN(4); } > FLASH
    .ARM.exidx :
    {
        PROVIDE_HIDDEN(__exidx_start = .);
        *(.ARM.exidx*)
        PROVIDE_HIDDEN(__exidx_end = .);
    } > FLASH
    /* What runs before main. */
    .init_array :
    {
        . = ALIGN(4);
        PROVIDE_HIDDEN(__preinit_array_start = .);
        KEEP(*(.preinit_array*))
        PROVIDE_HIDDEN(__preinit_array_end = .);
        PROVIDE_HIDDEN(__init_array_start = .);
        KEEP(*(SORT(.init_array.*)))
        KEEP(*(.init_array*))
        PROVIDE_HIDDEN(__init_array_end = .);
        PROVIDE_HIDDEN(__fini_array_start = .);
        KEEP(*(SORT(.fini_array.*)))
        KEEP(*(.fini_array*))
        PROVIDE_HIDDEN(__fini_array_end = .);
        . = ALIGN(4);
    } > FLASH

    /* With the functions of the HAL that run from RAM. */
    .data :
    {
        . = ALIGN(4);
        _sdata = .;
        *(.data*)
        *(.RamFunc*)
        . = ALIGN(4);
        _edata = .;
    } > RAM AT > FLASH
    _sidata = LOADADDR(.data);

    .bss (NOLOAD) :
    {
        . = ALIGN(4);
        _sbss = .;
        *(.bss*) *(COMMON)
        . = ALIGN(4);
        _ebss = .;
    } > RAM

    /* Free memory begins here, and the stack grows towards it. */
    .free (NOLOAD) :
    {
        . = ALIGN(8);
        _sstack = .;
        PROVIDE(end = .);
        PROVIDE(_end = .);
        . = . + _Min_Heap_Size;
        . = . + _Min_Stack_Size;
        . = ALIGN(8);
    } > RAM
}

/* For the memory that the STM32WB shares with its radio. This program has none. */
PROVIDE(_siMB_MEM2 = 0);
PROVIDE(_sMB_MEM2 = 0);
PROVIDE(_eMB_MEM2 = 0);
_bss_end = _ebss;

/* Device limits are independent of the application's usable regions. */
ASSERT(ORIGIN(FLASH) >= 0x08000000 && ORIGIN(FLASH) + LENGTH(FLASH) <= 0x08000000 + @FLASH@K, "FLASH exceeds device limits")
ASSERT(ORIGIN(RAM) >= @START@ && ORIGIN(RAM) + LENGTH(RAM) <= @START@ + @RAM@K, "RAM exceeds device limits")
ASSERT((ORIGIN(FLASH) % 1024) == 0, "Align the vector table to 1024 bytes")
ASSERT((_estack % 8) == 0, "Align the initial stack pointer to 8 bytes")
