cmake_minimum_required(VERSION 3.22)
project(nucleo-f031k6 C)

include(../common/nucleo.cmake)
nucleo(nucleo-f031k6 cortex-m0 f0 15 32K 4K)
