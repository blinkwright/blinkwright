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

# Clang describes the places of variables in another way. ARM_LLVM_BIN is the
# folder of Arm's LLVM compiler.
if [ -n "$ARM_LLVM_BIN" ]; then
    toolchain=$(cd "$ARM_LLVM_BIN/.." && pwd)
    "$ARM_LLVM_BIN/clang" --target=arm-none-eabi -mcpu=cortex-m4 -mfpu=none -mthumb -O2 -g \
        -fshort-enums -mglobal-merge -nostdlib -nostartfiles \
        -ffile-prefix-map="$PWD"=/sample -ffile-prefix-map="$toolchain"=/toolchain \
        -Tsample-clang.ld -Wl,-n -Wl,-eReset_Handler \
        sample.c -o sample-clang-O2.elf
fi
