cmake_minimum_required(VERSION 3.22)
project(nucleo-f401re C)

include(../common/nucleo.cmake)
nucleo(nucleo-f401re cortex-m4 f4 28 512K 96K)
