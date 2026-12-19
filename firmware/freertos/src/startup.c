/* Reset handler and vector table for STM32F405 and STM32F407. */
#include <stdint.h>

extern uint32_t _stack_top, _data_start, _data_end, _data_load, _bss_start, _bss_end;
extern int main(void);

void Reset_Handler(void);
void xPortSysTickHandler(void); void vPortSVCHandler(void); void xPortPendSVHandler(void);

void Default_Handler(void)
{
    for (;;) {
    }
}

void HardFault_Handler(void) __attribute__((weak, alias("Default_Handler")));

__attribute__((section(".vectors"), used)) static const uintptr_t vectors[16] = {
    [0] = (uintptr_t)&_stack_top,
    [1] = (uintptr_t)Reset_Handler,
    [2] = (uintptr_t)Default_Handler,
    [3] = (uintptr_t)HardFault_Handler,
    [4] = (uintptr_t)Default_Handler,
    [5] = (uintptr_t)Default_Handler,
    [6] = (uintptr_t)Default_Handler,
    [11] = (uintptr_t)vPortSVCHandler,
    [12] = (uintptr_t)Default_Handler,
    [14] = (uintptr_t)xPortPendSVHandler,
    [15] = (uintptr_t)xPortSysTickHandler,
};

void Reset_Handler(void)
{
    const uint32_t *from = &_data_load;

    for (uint32_t *to = &_data_start; to < &_data_end;) {
        *to++ = *from++;
    }
    for (uint32_t *to = &_bss_start; to < &_bss_end;) {
        *to++ = 0;
    }
    /* Full access to the floating point unit. */
    *(volatile uint32_t *)0xE000ED88u |= 0xFu << 20;
    __asm volatile("dsb\nisb");

    main();
    Default_Handler();
}
