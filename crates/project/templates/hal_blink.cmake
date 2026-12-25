target_compile_definitions(firmware PRIVATE USE_HAL_DRIVER @DEVICE@)
target_include_directories(firmware PRIVATE src "${hal}/Inc" "${cmsis}/Include" "${device}/Include")
target_sources(firmware PRIVATE
  "${device}/Source/Templates/system_stm32@LOWER@xx.c"
  "${hal}/Src/stm32@LOWER@xx_hal.c"
  "${hal}/Src/stm32@LOWER@xx_hal_cortex.c"
  "${hal}/Src/stm32@LOWER@xx_hal_gpio.c")
