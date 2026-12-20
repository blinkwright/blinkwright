#include "stm32@LOWER@xx_hal.h"

void SysTick_Handler(void)
{
    HAL_IncTick();
}

int main(void)
{
    SystemInit();
    if (HAL_Init() != HAL_OK) {
        for (;;) {}
    }
    __HAL_RCC_GPIO@BANK@_CLK_ENABLE();
    GPIO_InitTypeDef led = {
        .Pin = GPIO_PIN_@PIN@,
        .Mode = GPIO_MODE_OUTPUT_PP,
        .Pull = GPIO_NOPULL,
        .Speed = GPIO_SPEED_FREQ_LOW,
    };
    HAL_GPIO_Init(GPIO@BANK@, &led);
    for (;;) {
        HAL_GPIO_TogglePin(GPIO@BANK@, led.Pin);
        HAL_Delay(500);
    }
}
