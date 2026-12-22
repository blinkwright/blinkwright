#include <zephyr/kernel.h>
K_MSGQ_DEFINE(queue, sizeof(int), 4, 4);
K_SEM_DEFINE(ready, 3, 5);
K_EVENT_DEFINE(signals);
K_MEM_SLAB_DEFINE_STATIC(blocks, 16, 4, 4);
/* Prepared while the program runs. */
static struct { struct k_mutex lock; struct k_sem done; } bus;
static struct k_mutex unused;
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
static void tick(struct k_timer *timer) { busy++; }
K_TIMER_DEFINE(beat, tick, NULL);
/* Keeps the mutex, so that `waiter` waits for it. */
static void parked(void *a, void *b, void *c)
{
    void *block;

    k_mutex_init(&bus.lock);
    k_sem_init(&bus.done, 0, 1);
    k_mutex_lock(&bus.lock, K_FOREVER);
    k_mem_slab_alloc(&blocks, &block, K_NO_WAIT);
    k_sem_take(&ready, K_NO_WAIT);
    k_event_post(&signals, 5);
    k_timer_start(&beat, K_MSEC(50), K_MSEC(50));
    k_thread_suspend(k_current_get());
    for (;;) {}
}
static void waiter(void *a, void *b, void *c)
{
    k_msleep(20);
    k_mutex_lock(&bus.lock, K_FOREVER);
    k_mutex_lock(&unused, K_FOREVER);
}
K_THREAD_DEFINE(worker_id, 768, worker, 0, 0, 0, 5, 0, 0);
K_THREAD_DEFINE(blinker_id, 768, blinker, 0, 0, 0, 3, 0, 0);
K_THREAD_DEFINE(parked_id, 768, parked, 0, 0, 0, 2, 0, 0);
K_THREAD_DEFINE(waiter_id, 768, waiter, 0, 0, 0, 4, 0, 0);
int main(void) { k_thread_priority_set(k_current_get(), 9); float x = 1; for (;;) { x = scale(x, 1000); } }
