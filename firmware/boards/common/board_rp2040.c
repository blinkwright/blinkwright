/* Raspberry Pi Pico: the light is GP25, and the serial port is at UART0, GP0
 * for sending and GP1 for receiving. A timer of the PWM calls the interrupt. The
 * second core counts by itself. */
#include "board.h"
#include "hardware/clocks.h"
#include "hardware/gpio.h"
#include "hardware/irq.h"
#include "hardware/pwm.h"
#include "hardware/uart.h"
#include "pico/multicore.h"
#include "pico/stdlib.h"

#define LIGHT 25u
#define SLICE 7u

extern void SysTick_Handler(void);
extern void Timer_Handler(void);

uint32_t SystemCoreClock;

/* Only the second core changes it. */
volatile uint32_t second_core_count;

static void second_core(void)
{
    for (;;) {
        second_core_count++;
        sleep_ms(10);
    }
}

/* The name that the SDK gives to this interrupt. */
void isr_systick(void)
{
    SysTick_Handler();
}

void board_init(void)
{
    SystemCoreClock = clock_get_hz(clk_sys);

    gpio_init(LIGHT);
    gpio_set_dir(LIGHT, GPIO_OUT);

    uart_init(uart0, 115200u);
    gpio_set_function(0u, GPIO_FUNC_UART);
    gpio_set_function(1u, GPIO_FUNC_UART);

    /* It keeps running if only the first core was reset. */
    multicore_reset_core1();
    multicore_launch_core1(second_core);
}

void led_set(int on)
{
    gpio_put(LIGHT, on != 0);
}

void timer_start(uint32_t hz)
{
    pwm_set_wrap(SLICE, (uint16_t)(SystemCoreClock / hz - 1u));
    pwm_set_irq_enabled(SLICE, true);
    irq_set_exclusive_handler(PWM_IRQ_WRAP, Timer_Handler);
    irq_set_enabled(PWM_IRQ_WRAP, true);
    pwm_set_enabled(SLICE, true);
}

void timer_clear(void)
{
    pwm_clear_irq(SLICE);
}

void serial_send(char letter)
{
    uart_putc_raw(uart0, letter);
}

int serial_receive(void)
{
    return uart_is_readable(uart0) ? (int)uart_getc(uart0) : -1;
}
