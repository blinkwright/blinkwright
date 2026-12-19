cmake_minimum_required(VERSION 3.22)
project(nucleo-f031k6 C)

include(../common/board.cmake)
board(nucleo-f031k6 cortex-m0 f0 15 0x08000000 32K 4K)
