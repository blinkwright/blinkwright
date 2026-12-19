cmake_minimum_required(VERSION 3.22)
project(nucleo-f401re C)

include(../common/board.cmake)
board(nucleo-f401re cortex-m4 f4 28 0x08000000 512K 96K)
