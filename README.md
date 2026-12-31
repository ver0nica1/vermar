<div align="center">

<img src="crates/vermar-app/assets/logo.png" width="96" alt="Vermar logo">

# Vermar

English · [Español](README.es.md)

A fast launcher for Windows: press a key, type, done.

**Download:** [Windows](https://github.com/ver0nica1/vermar/releases/download/v0.2.1/Vermar-Setup-0.2.1.exe)


<img src="docs/vermar.gif" width="760" alt="Vermar in action: converting currency, searching emojis, browsing logos, and opening the Store">

</div>

## What it does

- **Opens** apps, files, projects, and Windows Settings pages.
- **Calculates** and converts units and currencies.
- **Keeps** what you copy, your notes, and the text you use often.
- **Translates** what you type or select.
- **Finds** emojis, colors, logos, and fonts.
- **Controls** Spotify and joins your Zoom meetings.
- **Grows** with the Store: more tools and Raycast extensions.

Available in English and Spanish.

## Compared to Raycast

| | Vermar | Raycast |
|---|---|---|
| Idle memory | **25 MB** | 395 MB |
| Disk space | **49 MB** | 562 MB |
| Running processes | **1** | 10 |
| Price | Free | Free, with a paid Pro plan |
| Raycast extensions | Yes, the ones made for Windows (a few not yet) | Yes, all the ones made for Windows |

<sub>Measured in December 2026 on the same Windows 11 PC, both in the background and with no extensions
open in Vermar. Raycast 2.18.1. To run extensions, Vermar needs Node.js, which is installed separately;
Raycast already includes it. Memory varies with use.</sub>

## Install

1. Download [Vermar for Windows](https://github.com/ver0nica1/vermar/releases/download/v0.2.1/Vermar-Setup-0.2.1.exe) (Windows 10 or 11, 64-bit).
2. Open it and click **Install**. No administrator permissions needed.
3. Press the `Win` key and start typing.

If Windows shows "Windows protected your PC", choose **More info → Run anyway**: it appears because the
installer isn't signed.

To use Raycast extensions, also install [Node.js](https://nodejs.org).

## Shortcuts

| Key | Action |
|---|---|
| `Win` | Open or close Vermar |
| `Enter` | Open the selected item |
| `Ctrl+K` | See more actions |
| `Backspace` | Go back |
| `Ctrl+,` | Settings |

Everything else, including how to build it, is in the [full guide](docs/guia.md) (in Spanish).

## Credits

Vermar is a lightweight alternative to Raycast for Windows. It has its own tools and also works with
Raycast extensions. It is not affiliated with Raycast.

## License

Vermar's code is under the [MIT](LICENSE) license. The installer is distributed under the GPL 3 because it
uses [Slint](https://slint.dev). More in [third-party licenses](LICENCIAS.txt).
