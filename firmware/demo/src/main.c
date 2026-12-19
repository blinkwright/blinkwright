#include <stdint.h>

#include "motor.h"

#define GPIOD_ODR (*(volatile uint32_t *)0x40020C14u)
#define LED_GREEN (1u << 12)

#define CONTROL_PERIOD_MS 1u
#define BLINK_PERIOD_MS 500u

extern float encoder_read_rpm(void);
extern float shunt_read_ma(void);
extern void pwm_set_duty(float duty);
extern void board_init(void);

static volatile uint32_t ticks_ms;
static motor_t motor;

void SysTick_Handler(void)
{
    ticks_ms++;
}

static void update_led(uint32_t now)
{
    static uint32_t last_toggle;

    if (now - last_toggle >= BLINK_PERIOD_MS) {
        GPIOD_ODR ^= LED_GREEN;
        last_toggle = now;
    }
}

int main(void)
{
    uint32_t last_control = 0;

    board_init();
    motor_init(&motor, 3000.0f);

    for (;;) {
        const uint32_t now = ticks_ms;

        if (now - last_control >= CONTROL_PERIOD_MS) {
            last_control = now;
            motor_step(&motor, encoder_read_rpm(), shunt_read_ma(), 0.001f);
            pwm_set_duty(motor.duty);
        }

        update_led(now);
    }
}
