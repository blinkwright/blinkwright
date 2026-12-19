#include <stdio.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/queue.h"
typedef struct { float speed; int count; bool on; } motor_t;
static motor_t motor;
static QueueHandle_t queue;
static volatile int crash_now;
static void write_to(volatile int *place) { *place = 1; }
static int __attribute__((noinline)) square(int value) { int result = value * value; motor.count = result; return result; }
static void worker(void *arg)
{
    int total = 0;
    for (;;) {
        int got;
        if (xQueueReceive(queue, &got, portMAX_DELAY)) {
            total += square(got);
            motor.speed = total * 0.5f;
        }
    }
}
void app_main(void)
{
    queue = xQueueCreate(4, sizeof(int));
    xTaskCreate(worker, "worker", 3072, NULL, 5, NULL);
    for (int i = 0;; i++) {
        xQueueSend(queue, &i, 0);
        motor.on = i & 1;
        if (crash_now)
            write_to((int *)4);
        vTaskDelay(10);
    }
}
