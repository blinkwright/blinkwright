/* Threads and objects of ThreadX, in the same states as in ../freertos. */
#include <stdint.h>

#include "tx_api.h"

#define STACK 768

static TX_QUEUE numbers;
static TX_SEMAPHORE ready;
static TX_MUTEX lock;
static TX_EVENT_FLAGS_GROUP signals;
static TX_TIMER beat, once;
static TX_BLOCK_POOL blocks;
static TX_BYTE_POOL bytes;
static ULONG numbers_memory[4], blocks_memory[20], bytes_memory[256];
static volatile float speed;
static volatile int busy;

static float scale(float value, int count)
{
    volatile float f = value;

    for (int i = 0; i < count; i++) {
        f = f * 1.5f;
        busy++;
    }
    return f;
}

static void worker(ULONG arg)
{
    ULONG got;
    int total = 0;

    for (;;) {
        if (tx_queue_receive(&numbers, &got, TX_WAIT_FOREVER) == TX_SUCCESS) {
            total += (int)got;
            speed = scale((float)total, 3);
        }
    }
}
static void blinker(ULONG arg)
{
    for (ULONG i = 0;; i++) {
        tx_queue_send(&numbers, &i, TX_NO_WAIT);
        tx_thread_sleep(10);
    }
}
static void spinner(ULONG arg) { float x = 1; for (;;) { x = scale(x, 1000); } }
/* Keeps the mutex, so that `waiter` waits for it. */
static void parked(ULONG arg)
{
    void *block;

    tx_mutex_get(&lock, TX_WAIT_FOREVER);
    tx_mutex_get(&lock, TX_WAIT_FOREVER);
    tx_block_allocate(&blocks, &block, TX_NO_WAIT);
    tx_byte_allocate(&bytes, &block, 100, TX_NO_WAIT);
    tx_event_flags_set(&signals, 5, TX_OR);
    tx_thread_suspend(tx_thread_identify());
    for (;;) {}
}
static void waiter(ULONG arg)
{
    tx_thread_sleep(20);
    tx_mutex_get(&lock, TX_WAIT_FOREVER);
    for (;;) {}
}
static void listener(ULONG arg)
{
    ULONG got;

    tx_event_flags_get(&signals, 8, TX_OR, &got, TX_WAIT_FOREVER);
    for (;;) {}
}
static void ended(ULONG arg) {}
static void tick(ULONG arg) { busy++; }

static void start(CHAR *name, VOID (*function)(ULONG), UINT priority)
{
    static TX_THREAD threads[7];
    static ULONG stacks[7][STACK / sizeof(ULONG)];
    static int next;

    tx_thread_create(&threads[next], name, function, 0, stacks[next], STACK,
                     priority, priority, TX_NO_TIME_SLICE, TX_AUTO_START);
    next++;
}

void tx_application_define(void *memory)
{
    tx_queue_create(&numbers, "numbers", 1, numbers_memory, sizeof(numbers_memory));
    tx_semaphore_create(&ready, "ready", 3);
    tx_mutex_create(&lock, "lock", TX_INHERIT);
    tx_event_flags_create(&signals, "signals");
    tx_timer_create(&beat, "beat", tick, 0, 50, 50, TX_AUTO_ACTIVATE);
    tx_timer_create(&once, "once", tick, 0, 100, 0, TX_NO_ACTIVATE);
    tx_block_pool_create(&blocks, "blocks", 16, blocks_memory, sizeof(blocks_memory));
    tx_byte_pool_create(&bytes, "bytes", bytes_memory, sizeof(bytes_memory));
    start("worker", worker, 5);
    start("blinker", blinker, 7);
    start("parked", parked, 8);
    start("waiter", waiter, 8);
    start("listener", listener, 8);
    start("ended", ended, 9);
    start("spinner", spinner, 20);
}

int main(void) { tx_kernel_enter(); }

/* What ThreadX wants to know about the chip. */
extern void _tx_timer_interrupt(void);
extern VOID *_tx_initialize_unused_memory;
extern uint32_t _bss_end;

void SysTick_Handler(void) { _tx_timer_interrupt(); }

void _tx_initialize_low_level(void)
{
    const uint32_t clock = 168000000, ticks = 1000;

    __asm volatile("cpsid i");
    _tx_initialize_unused_memory = &_bss_end;
    /* PendSV must be the least important, and the timer is a bit above it. */
    *(volatile uint32_t *)0xE000ED20u = 0x40FF0000u;
    *(volatile uint32_t *)0xE000E014u = clock / ticks - 1u;
    *(volatile uint32_t *)0xE000E018u = 0;
    *(volatile uint32_t *)0xE000E010u = 7;
}
