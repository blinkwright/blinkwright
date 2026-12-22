#include <stdio.h>

#include "pico/stdlib.h"

int main(void)
{
    stdio_init_all();
#ifdef PICO_DEFAULT_LED_PIN
    gpio_init(PICO_DEFAULT_LED_PIN);
    gpio_set_dir(PICO_DEFAULT_LED_PIN, GPIO_OUT);
#endif

    bool is_on = false;
    while (true) {
        is_on = !is_on;
#ifdef PICO_DEFAULT_LED_PIN
        // The LED of a Pico W hangs on its radio, which needs another library.
        gpio_put(PICO_DEFAULT_LED_PIN, is_on);
#endif
        printf("LED %s\n", is_on ? "on" : "off");
        sleep_ms(500);
    }
}
