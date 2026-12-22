/* Prints through the debugger with the C library, as `--specs=rdimon.specs`
 * does it. */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

extern void initialise_monitor_handles(void);
volatile int opened;

void SysTick_Handler(void)
{
}

/* The C library calls it at the end. */
void _fini(void)
{
}

int main(void)
{
    initialise_monitor_handles();
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("one %d\n", 1);
    /* A letter of two bytes, in two parts. */
    write(1, "\xc3", 1);
    write(1, "\xbc\n", 2);
    opened = fopen("secret.txt", "w") != NULL;
    fprintf(stderr, "opened %d, input %d\n", opened, getchar());
    exit(3);
}
