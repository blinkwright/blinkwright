# Blinkwright identity

The artwork of the project is the source of the official logo and app icon.

- `logo-light.svg` and `logo-dark.svg` contain the black and white wordmarks for light and dark backgrounds, with gold braces (`#EDBB59`). The name and ™ are vector outlines so they look the same without any installed fonts. See the [trademark policy](../../TRADEMARK.md). Keep their `width` and `height`: the window draws them with a multiple of it, and a Raspberry Pi 4 shows no picture above 4096.
- `readme-light.png` and `readme-dark.png` are the same wordmarks for the README, 1290 pixels wide and transparent. They render at three times the displayed width of 430 pixels. Make them again if the wordmark changes.
- `braces.svg` has only the two braces of the wordmark, in one colour that the program sets. The title bar of the window shows it.
- `app-icon.png` is the supplied 2048 × 2048 master icon.
- `app-icon-ui.png` is a 128 × 128 copy for small sizes. The start page of the program uses the wordmarks.
- `app-icon.icns` and `app-icon.ico` contain platform-specific icon sizes. The local macOS development bundle uses the ICNS resource.
