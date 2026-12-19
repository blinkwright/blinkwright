/* The board: clock, LED and a simulated motor, so the demo needs no wiring. */
#include <stdint.h>

#include "rtt.h"

#define REG(address) (*(volatile uint32_t *)(address))
#define RCC_CR REG(0x40023800u)
#define RCC_PLLCFGR REG(0x40023804u)
#define RCC_CFGR REG(0x40023808u)
#define RCC_AHB1ENR REG(0x40023830u)
#define FLASH_ACR REG(0x40023C00u)
#define GPIOD_MODER REG(0x40020C00u)
#define SYST_CSR REG(0xE000E010u)
#define SYST_RVR REG(0xE000E014u)
#define SYST_CVR REG(0xE000E018u)

#define CORE_CLOCK_HZ 168000000u
#define LOAD_PERIOD 4000u

static float speed = 2950.0f;
static float current = 600.0f;
static float applied_duty;
static uint32_t step;

/* An emulator may not have this bit, so the wait has a limit. */
static void wait_for(volatile uint32_t *reg, uint32_t mask, uint32_t value)
{
    for (uint32_t i = 0; i < 100000u && (*reg & mask) != value; i++) {
    }
}

static void clock_init(void)
{
    /* 16 MHz internal oscillator, through the PLL, to 168 MHz. */
    FLASH_ACR = 0x705u;
    RCC_PLLCFGR = 16u | (336u << 6) | (7u << 24);
    RCC_CR |= 1u << 24;
    wait_for(&RCC_CR, 1u << 25, 1u << 25);
    RCC_CFGR = (5u << 10) | (4u << 13) | 2u;
    wait_for(&RCC_CFGR, 3u << 2, 2u << 2);
}

void board_init(void)
{
    clock_init();
    rtt_print("motor control started\n");
    RCC_AHB1ENR |= 1u << 3;
    GPIOD_MODER = (GPIOD_MODER & ~(3u << 24)) | (1u << 24);

    SYST_RVR = CORE_CLOCK_HZ / 1000u - 1u;
    SYST_CVR = 0;
    SYST_CSR = 7u;
}

float encoder_read_rpm(void)
{
    return speed;
}

float shunt_read_ma(void)
{
    return current;
}

/* One millisecond of the motor. The load changes every two seconds. */
void pwm_set_duty(float duty)
{
    const float load = (step % LOAD_PERIOD) < LOAD_PERIOD / 2u ? 600.0f : 1050.0f;
    const float ripple = (step & 1u) != 0u ? 6.0f : -6.0f;

    if (step % LOAD_PERIOD == 0u) {
        rtt_print("load 600 mA\n");
    } else if (step % LOAD_PERIOD == LOAD_PERIOD / 2u) {
        rtt_print("load 1050 mA\n");
    }
    step++;
    applied_duty = duty;
    current += (load + (applied_duty * 6000.0f - speed) * 0.15f - current) * 0.02f + ripple;
    speed += (applied_duty * 6000.0f - speed - (load - 600.0f) * 0.8f) * 0.008f;
}
