/* What each board offers to the program. */
#ifndef BOARD_H
#define BOARD_H

#include <stdint.h>

#define REG(address) (*(volatile uint32_t *)(address))

/* The name that vendors use, so that debuggers know the speed of the core. */
extern uint32_t SystemCoreClock;

void board_init(void);
void led_set(int on);
/* Calls TIM2_IRQHandler so many times per second. */
void timer_start(uint32_t hz);
void timer_clear(void);
void serial_send(char letter);
/* The received letter, or -1. */
int serial_receive(void);

#endif
