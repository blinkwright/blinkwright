/* Nucleo-32 board with an STM32F031K6: the light is PB3, and the serial port of
 * the probe is at USART1, PA2 and PA15. */
#include "board.h"

#define RCC_CR REG(0x40021000u)
#define RCC_CFGR REG(0x40021004u)
#define RCC_AHBENR REG(0x40021014u)
#define RCC_APB2ENR REG(0x40021018u)
#define RCC_APB1ENR REG(0x4002101Cu)
#define FLASH_ACR REG(0x40022000u)
#define GPIOA_MODER REG(0x48000000u)
#define GPIOA_AFRL REG(0x48000020u)
#define GPIOA_AFRH REG(0x48000024u)
#define GPIOB_MODER REG(0x48000400u)
#define GPIOB_BSRR REG(0x48000418u)
#define USART1_CR1 REG(0x40013800u)
#define USART1_CR3 REG(0x40013808u)
#define USART1_BRR REG(0x4001380Cu)
#define USART1_ISR REG(0x4001381Cu)
#define USART1_RDR REG(0x40013824u)
#define USART1_TDR REG(0x40013828u)
#define TIM2_CR1 REG(0x40000000u)
#define TIM2_DIER REG(0x4000000Cu)
#define TIM2_SR REG(0x40000010u)
#define TIM2_ARR REG(0x4000002Cu)
#define NVIC_ISER0 REG(0xE000E100u)

uint32_t SystemCoreClock = 8000000u;

static void clock_init(void)
{
    /* 8 MHz internal oscillator, through the PLL, to 48 MHz. */
    FLASH_ACR = 0x11u;
    RCC_CFGR = 10u << 18;
    RCC_CR |= 1u << 24;
    while ((RCC_CR & (1u << 25)) == 0u) {
    }
    RCC_CFGR |= 2u;
    while ((RCC_CFGR & (3u << 2)) != (2u << 2)) {
    }
    SystemCoreClock = 48000000u;
}

void board_init(void)
{
    clock_init();
    RCC_AHBENR |= (1u << 17) | (1u << 18);
    RCC_APB1ENR |= 1u;
    RCC_APB2ENR |= 1u << 14;
    (void)RCC_APB2ENR;

    GPIOA_AFRL = (GPIOA_AFRL & ~0xF00u) | 0x100u;
    GPIOA_AFRH = (GPIOA_AFRH & ~0xF0000000u) | 0x10000000u;
    GPIOA_MODER = (GPIOA_MODER & ~((3u << 4) | (3u << 30))) | (2u << 4) | (2u << 30);
    GPIOB_MODER = (GPIOB_MODER & ~(3u << 6)) | (1u << 6);

    USART1_BRR = (SystemCoreClock + 57600u) / 115200u;
    /* Without OVRDIS, letters that come too fast end the reception for ever. */
    USART1_CR3 = 1u << 12;
    USART1_CR1 = (1u << 3) | (1u << 2) | 1u;
}

void led_set(int on)
{
    GPIOB_BSRR = on ? 1u << 3 : 1u << 19;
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
    while ((USART1_ISR & (1u << 7)) == 0u) {
    }
    USART1_TDR = (uint8_t)letter;
}

int serial_receive(void)
{
    return (USART1_ISR & (1u << 5)) != 0u ? (int)(USART1_RDR & 0xFFu) : -1;
}
