#!/bin/sh
# Rebuilds the programs used by the tests. Needs arm-none-eabi-gcc.
set -e
cd "$(dirname "$0")"
toolchain=$(cd "$(dirname "$(command -v arm-none-eabi-gcc)")/.." && pwd)
for level in 0 2; do
    arm-none-eabi-gcc -mcpu=cortex-m4 -mthumb -O$level -g -nostdlib -nostartfiles \
        -ffile-prefix-map="$PWD"=/sample -ffile-prefix-map="$toolchain"=/toolchain \
        -Wl,-Ttext=0x08000100 -Wl,--section-start=.vectors=0x08000000 \
        -Wl,-Tdata=0x20000000 -Wl,-eReset_Handler \
        sample.c -o sample-O$level.elf
done
