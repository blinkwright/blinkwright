/* One output channel in the memory layout of SEGGER RTT. A debugger finds it
 * by its name in RAM and reads it while the program runs. */
#include "rtt.h"

#include <stdint.h>

#define SIZE 1024u

typedef struct {
    const char *name;
    char *buffer;
    uint32_t size;
    volatile uint32_t written;
    volatile uint32_t read;
    uint32_t flags;
} channel_t;

static char buffer[SIZE];

struct {
    char id[16];
    int32_t up_count;
    int32_t down_count;
    channel_t up[1];
} _SEGGER_RTT = {
    .id = "SEGGER RTT",
    .up_count = 1,
    .down_count = 0,
    .up = {{.name = "Terminal", .buffer = buffer, .size = SIZE}},
};

/* Text that does not fit is lost: the program never waits for a debugger. */
void rtt_print(const char *text)
{
    channel_t *const up = &_SEGGER_RTT.up[0];
    uint32_t position = up->written;

    for (; *text != '\0'; text++) {
        const uint32_t next = (position + 1u) % SIZE;

        if (next == up->read) {
            break;
        }
        buffer[position] = *text;
        position = next;
    }
    /* The text must be in memory before the new position. */
    __asm volatile("dmb");
    up->written = position;
}
