/* Nucleo-64 boards with an STM32F401RE or F446RE: the light is PA5, and the
 * serial port of the probe is at USART2, PA2 and PA3. */
#include "board.h"

#define RCC_CR REG(0x40023800u)
#define RCC_PLLCFGR REG(0x40023804u)
#define RCC_CFGR REG(0x40023808u)
#define RCC_AHB1ENR REG(0x40023830u)
#define RCC_APB1ENR REG(0x40023840u)
#define FLASH_ACR REG(0x40023C00u)
#define GPIOA_MODER REG(0x40020000u)
#define GPIOA_BSRR REG(0x40020018u)
#define GPIOA_AFRL REG(0x40020020u)
#define USART2_SR REG(0x40004400u)
#define USART2_DR REG(0x40004404u)
#define USART2_BRR REG(0x40004408u)
#define USART2_CR1 REG(0x4000440Cu)
#define TIM2_CR1 REG(0x40000000u)
#define TIM2_DIER REG(0x4000000Cu)
#define TIM2_SR REG(0x40000010u)
#define TIM2_ARR REG(0x4000002Cu)
#define NVIC_ISER0 REG(0xE000E100u)

uint32_t SystemCoreClock = 16000000u;

static void clock_init(void)
{
    /* 16 MHz internal oscillator, through the PLL, to 84 MHz. */
    FLASH_ACR = 0x702u;
    RCC_PLLCFGR = 16u | (336u << 6) | (1u << 16) | (7u << 24) | (2u << 28);
    RCC_CR |= 1u << 24;
    while ((RCC_CR & (1u << 25)) == 0u) {
    }
    RCC_CFGR = (4u << 10) | 2u;
    while ((RCC_CFGR & (3u << 2)) != (2u << 2)) {
    }
    SystemCoreClock = 84000000u;
}

void board_init(void)
{
    clock_init();
    RCC_AHB1ENR |= 1u;
    RCC_APB1ENR |= (1u << 17) | 1u;
    (void)RCC_APB1ENR;

    GPIOA_AFRL = (GPIOA_AFRL & ~0xFF00u) | 0x7700u;
    GPIOA_MODER = (GPIOA_MODER & ~((3u << 4) | (3u << 6) | (3u << 10))) | (2u << 4) | (2u << 6) |
                  (1u << 10);

    USART2_BRR = (SystemCoreClock / 2u + 57600u) / 115200u;
    USART2_CR1 = (1u << 13) | (1u << 3) | (1u << 2);
}

void led_set(int on)
{
    GPIOA_BSRR = on ? 1u << 5 : 1u << 21;
}

void timer_start(uint32_t hz)
{
    TIM2_ARR = SystemCoreClock / hz - 1u;
    TIM2_DIER = 1u;
    NVIC_ISER0 = 1u << TIMER_IRQ;
    TIM2_CR1 = 1u;
}

void timer_clear(void)
{
    TIM2_SR = 0u;
}

void serial_send(char letter)
{
    while ((USART2_SR & (1u << 7)) == 0u) {
    }
    USART2_DR = (uint8_t)letter;
}

int serial_receive(void)
{
    return (USART2_SR & (1u << 5)) != 0u ? (int)(USART2_DR & 0xFFu) : -1;
}
