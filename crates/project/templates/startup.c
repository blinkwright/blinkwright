#include <stdint.h>

extern uint32_t _stack_top, _data_start, _data_end, _data_load, _bss_start, _bss_end;
extern int main(void);

void Reset_Handler(void)
{
    const uint32_t *from = &_data_load;
    for (uint32_t *to = &_data_start; to < &_data_end;) {
        *to++ = *from++;
    }
    for (uint32_t *to = &_bss_start; to < &_bss_end;) {
        *to++ = 0;
    }
    main();
    for (;;) {}
}

void Default_Handler(void)
{
    for (;;) {}
}

void SysTick_Handler(void) __attribute__((weak, alias("Default_Handler")));

/* Replace individual entries when enabling interrupts. */
__attribute__((section(".vectors"), used))
static const uintptr_t vectors[@COUNT@] = {
    [0] = (uintptr_t)&_stack_top,
    [1] = (uintptr_t)Reset_Handler,
    [2 ... 14] = (uintptr_t)Default_Handler,
    [15] = (uintptr_t)SysTick_Handler,
    [16 ... @LAST@] = (uintptr_t)Default_Handler,
};
