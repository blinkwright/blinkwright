#include <stdint.h>

#define REG(address) (*(volatile uint32_t *)(address))
#define CLOCK REG(@CLOCK@)
#define MODE REG(@PORT@)
#define OUTPUT REG(@PORT@ + 0x18u)
#define PIN @PIN@

int main(void)
{
    CLOCK |= 1u << @ENABLE@;
    (void)CLOCK;
    MODE = (MODE & ~(3u << (2 * PIN))) | (1u << (2 * PIN));
    for (;;) {
        OUTPUT = 1u << PIN;
        for (volatile unsigned i = 0; i < 400000; ++i) {}
        OUTPUT = 1u << (PIN + 16);
        for (volatile unsigned i = 0; i < 400000; ++i) {}
    }
}
