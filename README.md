# Noren

Live wallpapers and desktop personalisation for Windows 11, written in Rust.

![The Noren panel turning on a clock behind the figure, falling petals and a music card](docs/noren.gif)

- Videos (mp4, mkv, mov, wmv) and pictures as wallpapers
- A clock that sits behind the character in the wallpaper
- A music card with cover, progress and back, pause and skip buttons, for any player Windows knows about
- Filters, rain, snow, embers, petals and fireflies
- Accent colour, taskbar, mouse pointer, power mode and other Windows settings in one panel
- Pauses while a maximised window covers the desktop, when the PC is locked, and on battery saver

## Download

Get the zip for your PC from [Releases](https://github.com/imdefnotlore/noren/releases):

- `noren-windows-x64.zip` for Intel and AMD
- `noren-windows-arm64.zip` for Snapdragon

Unzip it to a folder you want to keep, such as `Documents\Noren`. The app isn't signed, so Windows may warn that the publisher is unknown.

## Use it

Run `noren.exe` and press **Ctrl + Alt + N**, or click the icon in the system tray.

Type what you want to change. Up and Down move, Left and Right change the value, Tab switches group, Esc closes.

The first time, choose **Add a wallpaper**. You can also drop files into the `library` folder next to `noren.exe`. Noren comes with no wallpapers.

To undo the changes Noren made to Windows, choose **Windows settings > Put back what I had**.

## Clock behind the character

This needs a model that finds the character. It is a separate 176 MB download:

```powershell
powershell -ExecutionPolicy Bypass -File get-model.ps1
```

Put the `model` folder next to `noren.exe`. Each wallpaper is processed once, in the background, when the clock is on. Without the model the clock sits in front.

The model was made for anime characters. Photos may not work well.

## Build

With Visual Studio's C++ build tools:

```powershell
cargo build --release
```

Without Visual Studio, install [llvm-mingw](https://github.com/mstorsjo/llvm-mingw), then:

```powershell
cargo build --release --target x86_64-pc-windows-gnullvm
```

Use `aarch64-pc-windows-gnullvm` for Snapdragon PCs.

## Known limits

- Only the main screen gets a wallpaper.
- Transparent taskbar styles need [TranslucentTB](https://github.com/TranslucentTB/TranslucentTB).
- Tested on one Snapdragon laptop so far. The Intel and AMD build has only run there through emulation, so it needs testers.

## Licence

[GPL-3.0](LICENSE). Credits are in [CREDITS.md](CREDITS.md).
