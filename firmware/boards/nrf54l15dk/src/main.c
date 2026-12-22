/* The same as the common program of the other boards, with Zephyr: an
 * interrupt, threads, a busy function, sleep, and text over the serial port.
 * Zephyr's start code keeps the debug port open. */
#include <zephyr/device.h>
#include <zephyr/drivers/gpio.h>
#include <zephyr/drivers/uart.h>
#include <zephyr/irq.h>
#include <zephyr/kernel.h>
#include <hal/nrf_timer.h>

#define TIMER_HZ 5000u
#define TIMER_IRQ DT_IRQN(DT_NODELABEL(timer20))

struct wave {
    int32_t level;
    int32_t step;
    uint32_t turns;
};

volatile uint32_t ticks_ms;
volatile struct wave wave = {.step = 25};
volatile int32_t average;

K_SEM_DEFINE(tick, 0, 1);
static const struct device *const serial = DEVICE_DT_GET(DT_CHOSEN(zephyr_console));
static const struct gpio_dt_spec led = GPIO_DT_SPEC_GET(DT_ALIAS(led0), gpios);

/* A triangle between -1000 and 1000. */
static void timer_handler(const void *unused)
{
    static uint32_t calls;

    nrf_timer_event_clear(NRF_TIMER20, NRF_TIMER_EVENT_COMPARE0);
    wave.level += wave.step;
    if (wave.level >= 1000 || wave.level <= -1000) {
        wave.step = -wave.step;
        wave.turns++;
    }
    if (++calls == TIMER_HZ / 1000u) {
        calls = 0;
        ticks_ms++;
        k_sem_give(&tick);
    }
}

static void timer_start(void)
{
    /* 1 MHz. */
    nrf_timer_prescaler_set(NRF_TIMER20, 4);
    nrf_timer_bit_width_set(NRF_TIMER20, NRF_TIMER_BIT_WIDTH_32);
    nrf_timer_cc_set(NRF_TIMER20, NRF_TIMER_CC_CHANNEL0, 1000000u / TIMER_HZ);
    nrf_timer_shorts_enable(NRF_TIMER20, NRF_TIMER_SHORT_COMPARE0_CLEAR_MASK);
    nrf_timer_int_enable(NRF_TIMER20, NRF_TIMER_INT_COMPARE0_MASK);
    IRQ_CONNECT(TIMER_IRQ, 3, timer_handler, NULL, 0);
    irq_enable(TIMER_IRQ);
    nrf_timer_task_trigger(NRF_TIMER20, NRF_TIMER_TASK_START);
}

static void print(const char *text)
{
    for (; *text != '\0'; text++) {
        uart_poll_out(serial, *text);
    }
}

__noinline static int32_t smooth(int32_t old, int32_t value)
{
    for (int i = 0; i < 200; i++) {
        old += (value - old) / 16;
    }
    return old;
}

static void blink(void *a, void *b, void *c)
{
    gpio_pin_configure_dt(&led, GPIO_OUTPUT_ACTIVE);
    for (;;) {
        k_msleep(500);
        gpio_pin_toggle_dt(&led);
    }
}
K_THREAD_DEFINE(blink_id, 768, blink, NULL, NULL, NULL, 5, 0, 0);

int main(void)
{
    uint32_t done = 0;

    timer_start();
    print("started\n");

    for (;;) {
        unsigned char letter;

        k_sem_take(&tick, K_FOREVER);
        if (uart_poll_in(serial, &letter) == 0) {
            print("got ");
            print((char[]){(char)letter, '\n', '\0'});
        }
        if (ticks_ms != done) {
            done = ticks_ms;
            average = smooth(average, wave.level);
            if (done % 1000u == 0u) {
                char text[24];

                snprintk(text, sizeof text, "second %u\n", done / 1000u);
                print(text);
            }
        }
    }
    return 0;
}
