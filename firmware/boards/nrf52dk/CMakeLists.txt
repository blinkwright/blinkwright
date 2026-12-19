cmake_minimum_required(VERSION 3.22)
project(nrf52dk C)

include(../common/board.cmake)
board(nrf52dk cortex-m4 nrf52 8 0x00000000 512K 64K)
