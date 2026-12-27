/* Small functions that the compiler puts into `main`, as those of Zephyr. */
#include "inlined.h"

void SysTick_Handler(void)
{
}

int main(void)
{
    if (is_ready(3)) {
        value = 1;
    }
    for (;;) {
        toggle(&value);
        value += 2; /* after the call */
    }
}
