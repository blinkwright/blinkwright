#include <zephyr/kernel.h>
K_MSGQ_DEFINE(queue, sizeof(int), 4, 4);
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

static void worker(void *a, void *b, void *c)
{
    int total = 0;
    for (;;) {
        int got;
        k_msgq_get(&queue, &got, K_FOREVER);
        total += got;
        speed = scale(total, 3);
    }
}
static void blinker(void *a, void *b, void *c)
{
    for (int i = 0;; i++) {
        k_msgq_put(&queue, &i, K_NO_WAIT);
        k_msleep(10);
    }
}
static void parked(void *a, void *b, void *c) { k_thread_suspend(k_current_get()); for (;;) {} }
K_THREAD_DEFINE(worker_id, 768, worker, 0, 0, 0, 5, 0, 0);
K_THREAD_DEFINE(blinker_id, 768, blinker, 0, 0, 0, 3, 0, 0);
K_THREAD_DEFINE(parked_id, 768, parked, 0, 0, 0, 2, 0, 0);
int main(void) { k_thread_priority_set(k_current_get(), 9); float x = 1; for (;;) { x = scale(x, 1000); } }
