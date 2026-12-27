static volatile int value;

static inline __attribute__((always_inline)) int is_ready(int wanted)
{
    value = wanted;
    return value == wanted;
}

static inline __attribute__((always_inline)) void write_twice(volatile int *place, int number)
{
    *place = number;
    *place = number + 1;
}

static inline __attribute__((always_inline)) void toggle(volatile int *place)
{
    write_twice(place, *place ^ 1);
}
