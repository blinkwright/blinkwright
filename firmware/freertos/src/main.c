#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"
static QueueHandle_t queue;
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

static void worker(void *arg)
{
    (void)arg;
    int total = 0;
    for (;;) {
        int got;
        if (xQueueReceive(queue, &got, portMAX_DELAY)) {
            total += got;
            speed = scale(total, 3);
        }
    }
}
static void blinker(void *arg)
{
    int period = *(int *)arg;
    for (int i = 0;; i++) {
        xQueueSend(queue, &i, 0);
        vTaskDelay(period);
    }
}
static void spinner(void *arg) { (void)arg; float x = 1; for (;;) { x = scale(x, 1000); } }
static void parked(void *arg) { (void)arg; vTaskSuspend(NULL); for (;;) {} }
int main(void)
{
    static int period = 10;
    queue = xQueueCreate(4, sizeof(int));
    xTaskCreate(worker, "worker", 256, NULL, 5, NULL);
    xTaskCreate(blinker, "blinker", 200, &period, 3, NULL);
    xTaskCreate(spinner, "spinner", 200, NULL, 1, NULL);
    xTaskCreate(parked, "parked", 200, NULL, 2, NULL);
    vTaskStartScheduler();
    for (;;) {}
}
