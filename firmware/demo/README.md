# Demo firmware

A small motor control loop for STM32F407. The motor is calculated by the program itself, so it needs no hardware. It is made for the emulated chip, where the tests of Blinkwright use it too.

```bash
cmake --preset debug && cmake --build --preset debug
```
