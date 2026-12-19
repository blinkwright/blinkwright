cmake_minimum_required(VERSION 3.22)
project(nucleo-f446re C)

include(../common/nucleo.cmake)
nucleo(nucleo-f446re cortex-m4 f4 28 512K 128K)
