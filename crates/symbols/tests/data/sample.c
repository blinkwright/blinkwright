/* Covers what debug information can describe. Build with ./build.sh */
#include <stdint.h>

typedef enum { MODE_OFF, MODE_ON = 5 } mode_t;

typedef struct {
    float gain;
    uint8_t low : 3;
    int8_t signed_bits : 4;
    union {
        uint32_t raw;
        uint8_t parts[4];
    };
    mode_t mode;
} channel_t;

struct node {
    struct node *next;
    int16_t values[2][3];
    const char *name;
};

static channel_t channels[3] = {[1] = {.gain = 1.5f, .low = 5, .signed_bits = -2, .raw = 0x04030201u, .mode = MODE_ON}};
static struct node second = {0, {{1, 2, 3}, {4, 5, -6}}, "second"};
static struct node first = {&second, {{0}}, "first"};
void (*callback)(void);
volatile uint32_t total;

static inline __attribute__((always_inline)) uint32_t twice(uint32_t value)
{
    uint32_t result = value * 2u;
    total += result;
    return result;
}

__attribute__((noinline)) uint32_t inner(uint32_t argument)
{
    uint32_t sum = argument;
    for (uint32_t i = 0; i < 3u; i++) {
        uint32_t square = i * i;
        sum += square;
        total = sum;
    }
    return twice(sum);
}

__attribute__((noinline)) uint32_t outer(channel_t *channel)
{
    uint32_t local = channel->raw;
    local += inner(local + 1u);
    return local;
}

void SysTick_Handler(void)
{
    total++;
}

void Reset_Handler(void)
{
    callback = SysTick_Handler;
    total = (uint32_t)first.next;
    for (;;) {
        outer(&channels[1]);
    }
}

__attribute__((section(".vectors"), used)) const uintptr_t vectors[16] = {
    [0] = 0x20020000u,
    [1] = (uintptr_t)Reset_Handler,
    [15] = (uintptr_t)SysTick_Handler,
};
