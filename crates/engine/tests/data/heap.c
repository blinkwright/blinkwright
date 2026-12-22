/* Takes memory and gives a part of it back, with each heap that is known. */
#include <stdint.h>
#include <string.h>

#ifdef FREERTOS
#include "FreeRTOS.h"
#include "task.h"
#define TAKE pvPortMalloc
#define GIVE vPortFree
void vTaskSuspendAll(void) {}
BaseType_t xTaskResumeAll(void) { return 0; }
void vPortEnterCritical(void) {}
void vPortExitCritical(void) {}
#ifdef PROTECTED
void vApplicationGetRandomHeapCanary(portPOINTER_SIZE_TYPE *canary) { *canary = 0x5A3C1234; }
#endif
#else
#include <stdlib.h>
#define TAKE malloc
#define GIVE free
#endif

void *first, *second, *third;

#ifdef REGIONS
static uint8_t low[2000], high[3000];
static const HeapRegion_t places[] = {{low, sizeof low}, {high, sizeof high}, {NULL, 0}};
#endif

/* The startup code wants them. */
void _init(void) {}
void SysTick_Handler(void) {}

__attribute__((noinline)) static void look(void)
{
    __asm volatile("nop"); /* stop here */
}

int main(void)
{
#ifdef REGIONS
    vPortDefineHeapRegions(places);
#endif
    look();
    first = TAKE(100);
    second = TAKE(200);
    third = TAKE(40);
#ifndef KEEPS
    GIVE(second);
#endif
    look();
    memset(first, 0x41, 120);
    look();
    for (;;) {
    }
}
