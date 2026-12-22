#include "FreeRTOS.h"
#include "queue.h"
#include "semphr.h"
#include "task.h"
#include "timers.h"
static QueueHandle_t queue;
/* Found in a part of a variable, by its own name, and without a variable. */
static struct { SemaphoreHandle_t ready[2]; SemaphoreHandle_t lock; } bus;
static TimerHandle_t once;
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
/* Keeps the mutex, so that `waiter` waits for it. */
static void parked(void *arg)
{
    (void)arg;
    xSemaphoreTake(bus.lock, portMAX_DELAY);
    vTaskSuspend(NULL);
    for (;;) {}
}
static void waiter(void *arg)
{
    (void)arg;
    vTaskDelay(20);
    xSemaphoreTake(bus.lock, portMAX_DELAY);
    for (;;) {}
}
static void reader(void *arg)
{
    int got;
    xQueueReceive((QueueHandle_t)arg, &got, portMAX_DELAY);
    for (;;) {}
}
static void tick(TimerHandle_t timer) { (void)timer; busy++; }
int main(void)
{
    static int period = 10;
    queue = xQueueCreate(4, sizeof(int));
    vQueueAddToRegistry(queue, "numbers");
    bus.ready[0] = xSemaphoreCreateBinary();
    bus.ready[1] = xSemaphoreCreateCounting(5, 3);
    bus.lock = xSemaphoreCreateMutex();
    xTimerStart(xTimerCreate("beat", 50, pdTRUE, NULL, tick), 0);
    once = xTimerCreate("once", 100, pdFALSE, NULL, tick);
    xTaskCreate(worker, "worker", 256, NULL, 5, NULL);
    xTaskCreate(blinker, "blinker", 200, &period, 3, NULL);
    xTaskCreate(spinner, "spinner", 200, NULL, 1, NULL);
    xTaskCreate(parked, "parked", 200, NULL, 2, NULL);
    xTaskCreate(waiter, "waiter", 200, NULL, 2, NULL);
    xTaskCreate(reader, "reader", 200, xQueueCreate(2, sizeof(int)), 2, NULL);
    vTaskStartScheduler();
    for (;;) {}
}
