#include "motor.h"

#define KP 0.0006f
#define KI 0.0021f
#define CURRENT_LIMIT_MA 1800.0f

static float clamp(float value, float low, float high)
{
    if (value < low) {
        return low;
    }
    return value > high ? high : value;
}

void motor_init(motor_t *motor, float target_rpm)
{
    *motor = (motor_t){
        .state = MOTOR_RUNNING,
        .target_rpm = target_rpm,
    };
}

/* PI speed controller. Called at a fixed rate from the control loop. */
void motor_step(motor_t *motor, float measured_rpm, float current_ma, float dt)
{
    motor->speed_rpm = measured_rpm;
    motor->current_ma = current_ma;

    if (current_ma > CURRENT_LIMIT_MA) {
        motor->state = MOTOR_FAULT;
        motor->duty = 0.0f;
        return;
    }

    const float error = motor->target_rpm - measured_rpm;
    motor->integral = clamp(motor->integral + error * dt, -400.0f, 400.0f);
    motor->duty = clamp(KP * error + KI * motor->integral, 0.0f, 1.0f);
}
