cmake_minimum_required(VERSION 3.22)
project(stm32f746g-disco C)

include(../common/board.cmake)
# The first 64K of its RAM never go through the cache. The rest does, which is
# harder for a debugger.
board(stm32f746g-disco cortex-m7 f7 28 0x08000000 1024K 256K 0x20010000)
