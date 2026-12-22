cmake_minimum_required(VERSION 3.22)
project(nucleo-c5a3zg C)

include(../common/board.cmake)
board(nucleo-c5a3zg cortex-m33 c5 40 0x08000000 1024K 256K)
