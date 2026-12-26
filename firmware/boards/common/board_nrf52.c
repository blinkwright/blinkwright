/* The nRF52-DK with an nRF52832: the first light is P0.17, and the serial port
 * of the probe is at P0.06 and P0.08. */
#include "board.h"

#define CLOCK_HFCLKSTART REG(0x40000000u)
#define CLOCK_HFCLKSTARTED REG(0x40000100u)
#define GPIO_OUTSET REG(0x50000508u)
#define GPIO_OUTCLR REG(0x5000050Cu)
#define GPIO_DIRSET REG(0x50000518u)
#define DEBUG_LOCK REG(0x40000558u)
#define DEBUG_SETTING REG(0x10001208u)
#define UART_STARTRX REG(0x40002000u)
#define UART_STARTTX REG(0x40002008u)
#define UART_RXDRDY REG(0x40002108u)
#define UART_TXDRDY REG(0x4000211Cu)
#define UART_ENABLE REG(0x40002500u)
#define UART_PSELTXD REG(0x4000250Cu)
#define UART_PSELRXD REG(0x40002514u)
#define UART_RXD REG(0x40002518u)
#define UART_TXD REG(0x4000251Cu)
#define UART_BAUDRATE REG(0x40002524u)
#define TIMER0_START REG(0x40008000u)
#define TIMER0_COMPARE0 REG(0x40008140u)
#define TIMER0_SHORTS REG(0x40008200u)
#define TIMER0_INTENSET REG(0x40008304u)
#define TIMER0_BITMODE REG(0x40008508u)
#define TIMER0_PRESCALER REG(0x40008510u)
#define TIMER0_CC0 REG(0x40008540u)
#define NVIC_ISER0 REG(0xE000E100u)

#define LED (1u << 17)
#define TXD 6u
#define RXD 8u

uint32_t SystemCoreClock = 64000000u;

void board_init(void)
{
    /* A new nRF52 stays open for debuggers only if its settings and its program
     * say so. Older ones never have this value. */
    if ((DEBUG_SETTING & 0xFFu) == 0x5Au) {
        DEBUG_LOCK = 0x5Au;
    }

    /* The crystal, because the internal oscillator is not exact. */
    CLOCK_HFCLKSTART = 1u;
    while (CLOCK_HFCLKSTARTED == 0u) {
    }

    GPIO_OUTSET = LED | (1u << TXD);
    GPIO_DIRSET = LED | (1u << TXD);
    UART_PSELTXD = TXD;
    UART_PSELRXD = RXD;
    UART_BAUDRATE = 0x01D7E000u; /* 115200 */
    UART_ENABLE = 4u;
    UART_STARTTX = 1u;
    UART_STARTRX = 1u;
}

void led_set(int on)
{
    /* The light is on when the pin is low. */
    if (on) {
        GPIO_OUTCLR = LED;
    } else {
        GPIO_OUTSET = LED;
    }
}

void timer_start(uint32_t hz)
{
    TIMER0_BITMODE = 3u;
    TIMER0_PRESCALER = 0u;
    TIMER0_CC0 = 16000000u / hz;
    TIMER0_SHORTS = 1u;
    TIMER0_INTENSET = 1u << 16;
    NVIC_ISER0 = 1u << TIMER_IRQ;
    TIMER0_START = 1u;
}

void timer_clear(void)
{
    TIMER0_COMPARE0 = 0u;
    /* Without this read, the interrupt can come a second time. */
    (void)TIMER0_COMPARE0;
}

void serial_send(char letter)
{
    UART_TXD = (uint8_t)letter;
    while (UART_TXDRDY == 0u) {
    }
    UART_TXDRDY = 0u;
}

int serial_receive(void)
{
    if (UART_RXDRDY == 0u) {
        return -1;
    }
    UART_RXDRDY = 0u;
    return (int)(UART_RXD & 0xFFu);
}
