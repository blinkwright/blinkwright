/* NUCLEO-C5A3ZG: the light is PA5, and the serial port of the probe is at
 * LPUART1, PA2 and PA3, with its two signals exchanged. */
#include "board.h"

#define RCC_AHB2ENR REG(0x44020C8Cu)
#define RCC_APB1LENR REG(0x44020C9Cu)
#define RCC_APB3ENR REG(0x44020CA8u)
#define GPIOA_MODER REG(0x42020000u)
#define GPIOA_BSRR REG(0x42020018u)
#define GPIOA_AFRL REG(0x42020020u)
#define LPUART1_CR1 REG(0x44002400u)
#define LPUART1_CR2 REG(0x44002404u)
#define LPUART1_BRR REG(0x4400240Cu)
#define LPUART1_ISR REG(0x4400241Cu)
#define LPUART1_RDR REG(0x44002424u)
#define LPUART1_TDR REG(0x44002428u)
#define TIM2_CR1 REG(0x40000000u)
#define TIM2_DIER REG(0x4000000Cu)
#define TIM2_SR REG(0x40000010u)
#define TIM2_ARR REG(0x4000002Cu)
#define NVIC_ISER(irq) REG(0xE000E100u + 4u * ((irq) / 32u))

/* A third of the internal oscillator, which the chip uses after a reset. */
uint32_t SystemCoreClock = 48000000u;

void board_init(void)
{
    RCC_AHB2ENR |= 1u;
    RCC_APB1LENR |= 1u;
    RCC_APB3ENR |= 1u << 6;
    (void)RCC_APB3ENR;

    GPIOA_AFRL = (GPIOA_AFRL & ~0xFF00u) | 0x3300u;
    GPIOA_MODER = (GPIOA_MODER & ~((3u << 10) | (3u << 6) | (3u << 4)))
        | (1u << 10) | (2u << 6) | (2u << 4);

    LPUART1_CR2 = 1u << 15;
    LPUART1_BRR = (uint32_t)((256ull * SystemCoreClock + 57600u) / 115200u);
    LPUART1_CR1 = (1u << 3) | (1u << 2) | 1u;
}

void led_set(int on)
{
    GPIOA_BSRR = on ? 1u << 5 : 1u << 21;
}

void timer_start(uint32_t hz)
{
    TIM2_ARR = SystemCoreClock / hz - 1u;
    TIM2_DIER = 1u;
    NVIC_ISER(TIMER_IRQ) = 1u << (TIMER_IRQ % 32u);
    TIM2_CR1 = 1u;
}

void timer_clear(void)
{
    TIM2_SR = 0u;
    /* The bus is slower than the core, which would come back at once. */
    __asm volatile("dsb");
}

void serial_send(char letter)
{
    while ((LPUART1_ISR & (1u << 7)) == 0u) {
    }
    LPUART1_TDR = (uint8_t)letter;
}

int serial_receive(void)
{
    return (LPUART1_ISR & (1u << 5)) != 0u ? (int)(LPUART1_RDR & 0xFFu) : -1;
}
