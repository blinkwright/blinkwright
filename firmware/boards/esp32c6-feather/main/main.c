/* A rainbow on the RGB light of the Adafruit ESP32-C6 Feather. Two tasks, a
 * queue, text over USB and RTT, and variables to change while it runs. The ESP32
 * Feather has no such light, and only shows the signal at GPIO27. */
#include <stdint.h>
#include <stdio.h>

#include "driver/gpio.h"
#include "driver/rmt_tx.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "rtt.h"

#if CONFIG_IDF_TARGET_ESP32
/* The debugger needs GPIO12 to GPIO15. */
#define LIGHT_PIN GPIO_NUM_27
#define POWER_PIN GPIO_NUM_33
#define SYMBOLS 64
#else
#define LIGHT_PIN GPIO_NUM_9
/* The light has power only while this pin is high. */
#define POWER_PIN GPIO_NUM_20
#define SYMBOLS 48
#endif

struct color {
    uint8_t red;
    uint8_t green;
    uint8_t blue;
};

struct light {
    int hue; /* 0 to 359 */
    int speed; /* degrees per step */
    int brightness; /* 0 to 255 */
    struct color color;
    unsigned turns;
};

volatile struct light light = {.speed = 2, .brightness = 40};
/* Set it to 1 with the debugger to see a crash. */
volatile int crash_now;

static QueueHandle_t colors;

__attribute__((noinline)) static struct color rainbow(int hue, int brightness)
{
    int up = brightness * (hue % 120) / 120;
    int down = brightness - up;

    switch (hue / 120) {
    case 0:
        return (struct color){.red = down, .green = up};
    case 1:
        return (struct color){.green = down, .blue = up};
    default:
        return (struct color){.blue = down, .red = up};
    }
}

/* Sends each color to the light, with the timing that a WS2812 wants. */
static void show(void *argument)
{
    const rmt_tx_channel_config_t channel_config = {
        .gpio_num = LIGHT_PIN,
        .clk_src = RMT_CLK_SRC_DEFAULT,
        .resolution_hz = 10000000,
        .mem_block_symbols = SYMBOLS,
        .trans_queue_depth = 1,
    };
    const rmt_bytes_encoder_config_t encoder_config = {
        .bit0 = {.duration0 = 3, .level0 = 1, .duration1 = 9, .level1 = 0},
        .bit1 = {.duration0 = 9, .level0 = 1, .duration1 = 3, .level1 = 0},
        .flags.msb_first = 1,
    };
    const rmt_transmit_config_t once = {0};
    rmt_channel_handle_t channel;
    rmt_encoder_handle_t encoder;
    struct color color;

    ESP_ERROR_CHECK(rmt_new_tx_channel(&channel_config, &channel));
    ESP_ERROR_CHECK(rmt_new_bytes_encoder(&encoder_config, &encoder));
    ESP_ERROR_CHECK(rmt_enable(channel));
    for (;;) {
        xQueueReceive(colors, &color, portMAX_DELAY);
        uint8_t data[] = {color.green, color.red, color.blue};
        ESP_ERROR_CHECK(rmt_transmit(channel, encoder, data, sizeof data, &once));
        ESP_ERROR_CHECK(rmt_tx_wait_all_done(channel, 100));
    }
}

__attribute__((noinline)) static void write_to(volatile int *place)
{
    *place = 1;
}

void app_main(void)
{
    ESP_ERROR_CHECK(gpio_set_direction(POWER_PIN, GPIO_MODE_OUTPUT));
    ESP_ERROR_CHECK(gpio_set_level(POWER_PIN, 1));
    colors = xQueueCreate(2, sizeof(struct color));
    xTaskCreate(show, "show", 3072, NULL, 5, NULL);
    printf("rainbow started\n");
    rtt_print("rainbow started\n");

    for (;;) {
        struct color color = rainbow(light.hue, light.brightness);
        int letter = getchar();

        light.color = color;
        xQueueSend(colors, &color, portMAX_DELAY);
        light.hue += light.speed;
        if (light.hue >= 360) {
            light.hue -= 360;
            light.turns++;
            printf("turn %u\n", light.turns);
            rtt_print("another turn\n");
        }
        if (letter != EOF && letter != '\n') {
            printf("got %c\n", letter);
        }
        if (crash_now) {
            write_to((int *)4);
        }
        vTaskDelay(pdMS_TO_TICKS(20));
    }
}
