#include "stm32@LOWER@xx_hal.h"

/* Watch it while the program runs. */
volatile uint32_t half_seconds;

/* ST's drivers count milliseconds with this interrupt. */
void SysTick_Handler(void)
{
    HAL_IncTick();
}

int main(void)
{
    if (HAL_Init() != HAL_OK) {
        for (;;) {}
    }
    /* The chip runs with the clock that it has after a reset. */
@LIGHT@    for (;;) {
@TOGGLE@        half_seconds++;
        HAL_Delay(500);
    }
}
