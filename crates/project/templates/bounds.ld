
/* Device limits are independent of the application's usable regions. */
ASSERT(ORIGIN(FLASH) >= 0x08000000 && ORIGIN(FLASH) + LENGTH(FLASH) <= 0x08000000 + @FLASH@, "FLASH exceeds device limits")
ASSERT(ORIGIN(RAM) >= 0x20000000 && ORIGIN(RAM) + LENGTH(RAM) <= 0x20000000 + @RAM@, "RAM exceeds device limits")
ASSERT((ORIGIN(FLASH) % 512) == 0, "Align the vector table to 512 bytes")
ASSERT((_stack_top % 8) == 0, "Align the initial stack pointer to 8 bytes")
