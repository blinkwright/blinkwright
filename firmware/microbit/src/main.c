#include <stdint.h>

#define REGISTER(address) (*(volatile uint32_t *)(address))

#define GPIO_OUTSET REGISTER(0x50000508u)
#define GPIO_OUTCLR REGISTER(0x5000050Cu)
#define GPIO_DIRSET REGISTER(0x50000518u)

#define TIMER1_START REGISTER(0x40009000u)
#define TIMER1_COMPARE0 REGISTER(0x40009140u)
#define TIMER1_SHORTS REGISTER(0x40009200u)
#define TIMER1_INTENSET REGISTER(0x40009304u)
#define TIMER1_PRESCALER REGISTER(0x40009510u)
#define TIMER1_CC0 REGISTER(0x40009540u)
#define NVIC_ISER REGISTER(0xE000E100u)

#define PERIOD_US 10000u

static const uint8_t lights[] = {4, 5, 6, 7};

static volatile uint32_t ticks;
static uint32_t position;
/* Begins with a value, so that the program also has data to copy. */
static uint32_t rounds = 100;

void TIMER1_Handler(void)
{
    TIMER1_COMPARE0 = 0;
    ticks++;
}

static void timer_init(void)
{
    TIMER1_PRESCALER = 4; /* 16 MHz / 2^4 */
    TIMER1_CC0 = PERIOD_US;
    TIMER1_SHORTS = 1;
    TIMER1_INTENSET = 1u << 16;
    NVIC_ISER = 1u << 9;
    TIMER1_START = 1;
}

static void next_light(void)
{
    GPIO_OUTCLR = 1u << lights[position];
    position++;
    if (position == sizeof lights) {
        position = 0;
        rounds++;
    }
    GPIO_OUTSET = 1u << lights[position];
}

int main(void)
{
    uint32_t last = 0;

    for (uint32_t i = 0; i < sizeof lights; i++) {
        GPIO_DIRSET = 1u << lights[i];
    }
    timer_init();

    for (;;) {
        if (ticks != last) {
            last = ticks;
            next_light();
        }
    }
}
