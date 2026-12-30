idf_component_register(
    SRCS ../../esp32c6-feather/main/main.c ../../../demo/src/rtt.c
    INCLUDE_DIRS ../../../demo/src
    PRIV_REQUIRES esp_driver_rmt esp_driver_gpio)
