/* Something of everything that a debugger shows: two interrupts, a busy
 * function, sleep, text over the serial port, the SWO pin and RTT, and
 * variables that change. */
#include "board.h"
#include "rtt.h"

#define SYST_CSR REG(0xE000E010u)
#define SYST_RVR REG(0xE000E014u)
#define SYST_CVR REG(0xE000E018u)
#define SCB_SCR REG(0xE000ED10u)
#define ITM_PORT0 REG(0xE0000000u)
#define ITM_TER REG(0xE0000E00u)
#define ITM_TCR REG(0xE0000E80u)

struct wave {
    int32_t level;
    int32_t step;
    uint32_t turns;
};

volatile uint32_t ticks_ms;
volatile struct wave wave = {.step = 25};
volatile int32_t average;
/* Set it to 1 with the debugger, which then gets a text. Without a debugger,
 * the core would crash there. */
volatile uint32_t semihosting_now;
/* Set it to 1 with the debugger, and the program crashes in `crash`. */
volatile uint32_t crash_now;
/* Set it to 1 with the debugger, and the core sleeps deeply until it is 0. An
 * STM32 is in Stop then. */
volatile uint32_t stop_now;
volatile uint32_t wakes;

#define TIMER_HZ 5000u

void SysTick_Handler(void)
{
#ifndef BOARD_nrf52
    ticks_ms++;
#endif
}

/* SysTick of an nRF52 stands still while the core sleeps, but not while a
 * debugger is connected. So its time comes from the timer. */
static void count_time(void)
{
#ifdef BOARD_nrf52
    static uint32_t calls;

    if (++calls == TIMER_HZ / 1000u) {
        calls = 0;
        ticks_ms++;
    }
#endif
}

/* A triangle between -1000 and 1000. */
void Timer_Handler(void)
{
    timer_clear();
    count_time();
    wave.level += wave.step;
    if (wave.level >= 1000 || wave.level <= -1000) {
        wave.step = -wave.step;
        wave.turns++;
    }
}

static void swo_send(char letter)
{
#if __ARM_ARCH >= 7
    /* Only when a debugger has switched it on. */
    if ((ITM_TCR & 1u) != 0u && (ITM_TER & 1u) != 0u) {
        while (ITM_PORT0 == 0u) {
        }
        *(volatile uint8_t *)&ITM_PORT0 = (uint8_t)letter;
    }
#else
    (void)letter;
#endif
}

static void semihost(const char *text)
{
    register uint32_t wish __asm("r0") = 4u;
    register const char *place __asm("r1") = text;

    __asm volatile("bkpt 0xAB" : "+r"(wish) : "r"(place) : "memory");
}

static void print(const char *text)
{
    rtt_print(text);
    for (; *text != '\0'; text++) {
        serial_send(*text);
        swo_send(*text);
    }
}

static void print_number(uint32_t number)
{
    char digits[11];
    int at = sizeof digits - 1;

    digits[at] = '\0';
    do {
        digits[--at] = (char)('0' + number % 10u);
        number /= 10u;
    } while (number != 0u);
    print(&digits[at]);
}

__attribute__((noinline)) static int32_t smooth(int32_t old, int32_t value)
{
    for (int i = 0; i < 200; i++) {
        old += (value - old) / 16;
    }
    return old;
}

/* Nothing answers there. A Cortex-M3 or M4 notices it only later. */
__attribute__((noinline)) static void crash(void)
{
    *(volatile uint32_t *)0xFFFFFFF0u = 1u;
}

__attribute__((noinline)) static void deep_sleep(void)
{
    const uint32_t sleepdeep = 1u << 2;

    SCB_SCR |= sleepdeep;
    while (stop_now != 0u) {
        __asm volatile("dsb");
        __asm volatile("wfi");
        wakes++;
    }
    SCB_SCR &= ~sleepdeep;
}

int main(void)
{
    uint32_t done = 0;

    board_init();
    SYST_RVR = SystemCoreClock / 1000u - 1u;
    SYST_CVR = 0;
    SYST_CSR = 7u;
    timer_start(TIMER_HZ);
    print("started\n");

    for (;;) {
        int letter = serial_receive();

        if (letter >= 0) {
            print("got ");
            print((char[]){(char)letter, '\n', '\0'});
        }
        if (semihosting_now != 0u) {
            semihosting_now = 0u;
            semihost("through the debugger\n");
        }
        if (crash_now != 0u) {
            crash();
        }
        if (stop_now != 0u) {
            deep_sleep();
        }
        if (ticks_ms != done) {
            done = ticks_ms;
            average = smooth(average, wave.level);
            if (done % 500u == 0u) {
                led_set(done % 1000u == 0u);
            }
            if (done % 1000u == 0u) {
                print("second ");
                print_number(done / 1000u);
                print("\n");
            }
        }
        __asm volatile("wfi");
    }
}
