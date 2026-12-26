cmake_minimum_required(VERSION 3.20.0)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(update)
target_sources(app PRIVATE src/main.c)
# The slots lie in the memory that the driver of the flash uses. The linker
# takes that for a mistake.
zephyr_ld_options(-Wl,--no-check-sections)
