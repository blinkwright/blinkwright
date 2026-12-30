# What can break something, and what only the user does

## The chip drives real things

Before you write, reset, halt or start a program, think of what hangs at the pins. A halted control loop can leave a transistor on. Say what you are going to do, and wait if the user has not asked for it.

Reading is safe for the program. Some registers of peripherals change when they are read, such as the data register of a UART. Over MCP, Blinkwright refuses these.

## Only the user decides

| What | Why | How |
| --- | --- | --- |
| Erase the whole flash | The program and stored data are lost, also calibration and keys | `blinkwright erase` only shows what is lost. MCP: `erase_chip` |
| Change option bytes or a protection | Can erase the flash or make the chip hard to reach | `blinkwright options set NAME=VALUE` only shows what would happen. MCP: `change_option_bytes`, first with `save: false` |
| Unlock a locked chip | Only erasing opens it | As above |
| Accept a licence | It is a contract of the user | In the window, or with `--accept-licence` |
| Install tools, or anything with a password | It changes their computer | Name what is missing and how large it is |
| Push commits | It leaves their computer | No tool does it |

**On the command line**, `--confirm` and `--erase` are the user's word. Never add them yourself, also if you know the code. Show the plan and the command, and let the user run it.

**Over MCP**, Blinkwright asks the user in a dialog of your program, and only that answer counts. Explain before why it is needed. If the user says no, do not ask again. If your program cannot show the dialog, the tool tells how the user does it by hand.

## Before you suggest to erase

- `program_chip`, `blinkwright debug` and `blinkwright flash` erase what they write. A full erase is rarely the answer. On an ESP32 it can be: an upload leaves what the program has stored, such as old settings in NVS.
- Ask whether the chip holds data that nobody can restore: calibration, serial numbers, keys, logs. `blinkwright memory read <address> <length> --output <file>` saves a part first.
- A device whose flash is protected may be so on purpose.

## Afterwards

Say what has changed and how to go back. The answer of a change of option bytes names the values from before.
