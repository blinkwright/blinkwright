# Nordic firmware

Four lights that run in a circle, for the nRF51822 of the BBC micro:bit. It is made for the emulated chip, where the tests of Blinkwright use it: they write it through the flash controller, as on a real chip.

```bash
cmake --preset debug && cmake --build --preset debug
```
