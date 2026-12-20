#pragma once

#define HAL_MODULE_ENABLED
#define HAL_CORTEX_MODULE_ENABLED
#define HAL_GPIO_MODULE_ENABLED
#define HAL_FLASH_MODULE_ENABLED
#define HAL_RCC_MODULE_ENABLED
#define TICK_INT_PRIORITY ((1U << __NVIC_PRIO_BITS) - 1U)
#define USE_RTOS 0U
#define PREFETCH_ENABLE 0U
#define INSTRUCTION_CACHE_ENABLE 0U
#define DATA_CACHE_ENABLE 0U
#define assert_param(expr) ((void)0U)

#include "stm32@LOWER@xx_hal_rcc.h"
#include "stm32@LOWER@xx_hal_gpio.h"
#include "stm32@LOWER@xx_hal_cortex.h"
#include "stm32@LOWER@xx_hal_flash.h"
