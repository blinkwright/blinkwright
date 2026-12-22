/* The description of an external flash, as in ST's loaders for
   STM32CubeProgrammer. The functions do nothing: only the emulated chip uses
   this file, and Blinkwright simulates its memory.

   arm-none-eabi-gcc -mcpu=cortex-m4 -mthumb -nostdlib -Os \
       -Wl,-Ttext=0x20000004,--build-id=none,-N -e Init \
       loader.c -o SIMULATED_STM32F407.stldr */
#include <stdint.h>

struct sectors {
    uint32_t count, size;
};

struct storage {
    char name[100];
    uint16_t kind;
    uint32_t address, size, page;
    uint8_t empty;
    struct sectors sectors[10];
};

__attribute__((used)) const struct storage StorageInfo = {
    .name = "Simulated flash of 16 MiB",
    .kind = 3, /* NOR flash */
    .address = 0x90000000,
    .size = 0x1000000,
    .page = 0x100,
    .empty = 0xFF,
    .sectors = {{256, 0x10000}},
};

int Init(void)
{
    return 1;
}
