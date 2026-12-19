#ifndef MOTOR_H
#define MOTOR_H

#include <stdint.h>

typedef enum {
    MOTOR_IDLE,
    MOTOR_RUNNING,
    MOTOR_FAULT,
} motor_state_t;

typedef struct {
    motor_state_t state;
    float speed_rpm;
    float target_rpm;
    float current_ma;
    float duty;
    float integral;
} motor_t;

void motor_init(motor_t *motor, float target_rpm);
void motor_step(motor_t *motor, float measured_rpm, float current_ma, float dt);

#endif
