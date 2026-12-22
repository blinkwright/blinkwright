/* STM32F746G-DISCO: the light is PI1, and the serial port of the probe is at
 * USART1, PA9 and PB7. Both caches are on. */
#include "board.h"

#define RCC_CR REG(0x40023800u)
#define RCC_PLLCFGR REG(0x40023804u)
#define RCC_CFGR REG(0x40023808u)
#define RCC_AHB1ENR REG(0x40023830u)
#define RCC_APB1ENR REG(0x40023840u)
#define RCC_APB2ENR REG(0x40023844u)
#define FLASH_ACR REG(0x40023C00u)
#define GPIOA_MODER REG(0x40020000u)
#define GPIOA_AFRH REG(0x40020024u)
#define GPIOB_MODER REG(0x40020400u)
#define GPIOB_AFRL REG(0x40020420u)
#define GPIOI_MODER REG(0x40022000u)
#define GPIOI_BSRR REG(0x40022018u)
#define USART1_CR1 REG(0x40011000u)
#define USART1_BRR REG(0x4001100Cu)
#define USART1_ISR REG(0x4001101Cu)
#define USART1_RDR REG(0x40011024u)
#define USART1_TDR REG(0x40011028u)
#define TIM2_CR1 REG(0x40000000u)
#define TIM2_DIER REG(0x4000000Cu)
#define TIM2_SR REG(0x40000010u)
#define TIM2_ARR REG(0x4000002Cu)
#define NVIC_ISER0 REG(0xE000E100u)
#define SCB_CCR REG(0xE000ED14u)
#define SCB_CCSIDR REG(0xE000ED80u)
#define SCB_CSSELR REG(0xE000ED84u)
#define SCB_ICIALLU REG(0xE000EF50u)
#define SCB_DCISW REG(0xE000EF60u)

uint32_t SystemCoreClock = 16000000u;

static void barrier(void)
{
    __asm volatile("dsb\n isb" ::: "memory");
}

/* A reset switches the caches off, but leaves what is in them. */
static void caches_on(void)
{
    uint32_t size;

    SCB_ICIALLU = 0u;
    barrier();
    SCB_CSSELR = 0u;
    barrier();
    size = SCB_CCSIDR;
    for (uint32_t set = 0; set <= ((size >> 13) & 0x7FFFu); set++) {
        for (uint32_t way = 0; way < 4u; way++) {
            SCB_DCISW = (way << 30) | (set << 5);
        }
    }
    barrier();
    SCB_CCR |= (1u << 16) | (1u << 17);
    barrier();
}

static void clock_init(void)
{
    /* 16 MHz internal oscillator, through the PLL, to 84 MHz. */
    FLASH_ACR = 0x302u;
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
    caches_on();
    clock_init();
    RCC_AHB1ENR |= (1u << 8) | 3u;
    RCC_APB1ENR |= 1u;
    RCC_APB2ENR |= 1u << 4;
    (void)RCC_APB2ENR;

    GPIOA_AFRH = (GPIOA_AFRH & ~0xF0u) | 0x70u;
    GPIOA_MODER = (GPIOA_MODER & ~(3u << 18)) | (2u << 18);
    GPIOB_AFRL = (GPIOB_AFRL & ~0xF0000000u) | 0x70000000u;
    GPIOB_MODER = (GPIOB_MODER & ~(3u << 14)) | (2u << 14);
    GPIOI_MODER = (GPIOI_MODER & ~(3u << 2)) | (1u << 2);

    USART1_BRR = (SystemCoreClock + 57600u) / 115200u;
    USART1_CR1 = (1u << 3) | (1u << 2) | 1u;
}

void led_set(int on)
{
    GPIOI_BSRR = on ? 1u << 1 : 1u << 17;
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
    /* The bus is slower than the core, which would come back at once. */
    __asm volatile("dsb");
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
