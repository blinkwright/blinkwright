/* Uses the 16 MiB flash memory beside the chip of an STM32F746G-DISCO: tells
 * which one it is, then reads a table and runs a function there. */
#include <stdint.h>

#define REG(address) (*(volatile uint32_t *)(address))
#define RCC_AHB1ENR REG(0x40023830u)
#define RCC_AHB3ENR REG(0x40023838u)
#define QUADSPI_CR REG(0xA0001000u)
#define QUADSPI_DCR REG(0xA0001004u)
#define QUADSPI_SR REG(0xA0001008u)
#define QUADSPI_FCR REG(0xA000100Cu)
#define QUADSPI_DLR REG(0xA0001010u)
#define QUADSPI_CCR REG(0xA0001014u)
#define QUADSPI_DR (*(volatile uint8_t *)0xA0001020u)

/* On one wire, or on four. */
#define COMMAND(lines, code) (((lines) << 8) | (code))
#define DATA (1u << 24)
#define READ (1u << 26)
#define MAPPED (3u << 26)
#define ADDRESS_24 ((1u << 10) | (2u << 12))

uint32_t SystemCoreClock = 16000000u;

/* Micron N25Q128A: 0x20BA18. Winbond W25Q128JV: 0xEF4018. */
volatile uint32_t flash_id;
volatile uint32_t flash_status;
volatile uint32_t sum;
volatile uint32_t turns;

#if EXTERNAL
#define TEN(n) n, n * 3u, n * 5u, n * 7u, n * 11u, n * 13u, n * 17u, n * 19u, n * 23u, n * 29u
__attribute__((section(".external.table"))) const uint32_t table[] = {
    TEN(1u), TEN(2u), TEN(3u), TEN(4u), TEN(5u), TEN(6u), TEN(7u), TEN(8u),
};

__attribute__((section(".external.code"), noinline)) uint32_t add_table(uint32_t start)
{
    uint32_t result = start;

    for (uint32_t i = 0; i < sizeof table / sizeof table[0]; i++) {
        result += table[i];
    }
    return result;
}
#endif

void SysTick_Handler(void)
{
}

void Timer_Handler(void)
{
}

static void alternate(uint32_t port, uint32_t pin, uint32_t function)
{
    volatile uint32_t *const mode = (volatile uint32_t *)port;
    volatile uint32_t *const speed = mode + 2;
    volatile uint32_t *const select = mode + 8 + pin / 8u;

    *select = (*select & ~(15u << (pin % 8u * 4u))) | (function << (pin % 8u * 4u));
    *speed |= 3u << (pin * 2u);
    *mode = (*mode & ~(3u << (pin * 2u))) | (2u << (pin * 2u));
}

static void finish(void)
{
    while ((QUADSPI_SR & 2u) == 0u) {
    }
    QUADSPI_FCR = 2u;
    while ((QUADSPI_SR & 32u) != 0u) {
    }
}

static void command(uint32_t what)
{
    QUADSPI_CCR = what;
    finish();
}

static uint32_t ask(uint32_t code, uint32_t length)
{
    uint32_t answer = 0;

    QUADSPI_DLR = length - 1u;
    QUADSPI_CCR = COMMAND(1u, code) | DATA | READ;
    while (length-- != 0u) {
        while ((QUADSPI_SR & 6u) == 0u) {
        }
        answer = (answer << 8) | QUADSPI_DR;
    }
    finish();
    return answer;
}

int main(void)
{
    RCC_AHB1ENR |= (1u << 1) | (1u << 3) | (1u << 4);
    RCC_AHB3ENR |= 2u;
    (void)RCC_AHB3ENR;
    alternate(0x40020400u, 2u, 9u);
    alternate(0x40020400u, 6u, 10u);
    alternate(0x40020C00u, 11u, 9u);
    alternate(0x40020C00u, 12u, 9u);
    alternate(0x40020C00u, 13u, 9u);
    alternate(0x40021000u, 2u, 9u);

    /* 16 MiB, at 8 MHz. */
    QUADSPI_CR = 0u;
    QUADSPI_DCR = (23u << 16) | (4u << 8);
    QUADSPI_CR = (1u << 24) | (1u << 4) | 1u;

    /* It keeps its mode when only the chip is reset, so both are tried. */
    command(COMMAND(3u, 0x66u));
    command(COMMAND(3u, 0x99u));
    command(COMMAND(1u, 0x66u));
    command(COMMAND(1u, 0x99u));
    for (volatile uint32_t i = 0; i < 2000u; i++) {
    }
    flash_id = ask(0x9Fu, 3u);
    flash_status = ask(0x05u, 1u);

    QUADSPI_CCR = COMMAND(1u, 0x03u) | ADDRESS_24 | DATA | MAPPED;
    for (;;) {
#if EXTERNAL
        sum = add_table(0u);
#endif
        turns++;
    }
}
