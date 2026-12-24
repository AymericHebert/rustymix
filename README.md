<p align="center">
  <img src="docs/icon.png" width="88" alt="">
</p>

<h1 align="center">RustyMix</h1>

<p align="center">
  Control game, voice chat, media and background audio from one Windows mixer.
</p>

<p align="center">
  <a href="https://github.com/AymericHebert/rustymix/releases/latest">Download for Windows</a> ·
  <a href="https://github.com/AymericHebert/rustymix/issues">Report an issue</a> ·
  <a href="https://github.com/AymericHebert/rustymix/blob/main/LICENSE">MIT license</a>
</p>

RustyMix is a standalone companion to [rustyfiles](https://github.com/gelenmedya/rustyfiles).
By default each app keeps its current output. You can select a device for each playback group, adjust the Windows microphone and use ChatMix without installing a driver.

**Channel strips preview** adds:

- **A headset EQ** for everything your headset plays: ten bands, [AutoEq](https://github.com/jaakkopasanen/AutoEq) headphone downloads, stereo width and smart volume.
- **Microphone noise cancellation** with RNNoise, a gate, a compressor and an EQ. Discord and games keep using your normal microphone.

Both run inside Windows' own audio engine, with no driver and no virtual cable. Setting them up takes administrator permission once and stops the sound for a few seconds.

See [how it works and its limits](docs/channel-strips.md). Build this branch from source to try the preview.

## Install

1. Open the [latest release](https://github.com/AymericHebert/rustymix/releases/latest) and download the **x64** ZIP for Intel or AMD PCs, or **arm64** for Windows on Arm.
2. Extract the ZIP to a folder you want to keep. Run **rustymix.exe**.
3. Start playing audio in an app to see it in the mixer.

When RustyMix appears in the rustyfiles catalog, you can also use **Settings → Add-ons → RustyMix → Install**, then **Open**.

> [!TIP]
> If you use SteelSeries GG, turn off Sonar while RustyMix is running so both mixers don't adjust the same apps.

## Set up your mix

The channel strips preview adds these controls to version 0.3.0.

| Task | Where to find it |
| --- | --- |
| Select an output | Click the device in Game, Chat, Media or Aux. |
| Tune the headset | Open **Equalizer → Headset** and click **Set up headset EQ** once. Then move a band. |
| Find headphone EQ | Open **Profiles → Online → Load AutoEq index**. |
| Clean up the mic | Open **Microphone** and click **Set up the microphone** once. |
| Group apps | In **Mixer**, drag an app into **Game**, **Chat**, **Media** or **Aux**. |
| Adjust volume | Use a group slider to adjust several apps together. Each app keeps its own relative level. |
| Balance game and voice | Drag **ChatMix** toward the side you want to hear more clearly. Center it to restore both groups to their set levels. |
| Find an app | In **Apps**, search by name or executable and filter by playback, visibility or group. Add an executable such as `game.exe` before it starts. |
| Hide and mute | Turn on **Hidden** in **Apps**. Use the **Hidden** filter to bring the app back with its saved volume, even after it closes. |

**Example** — Put Discord in Chat and your game in Game. Move ChatMix toward Chat to lower the game while keeping your teammates at their current volume. Media and Aux stay unchanged unless you enable those options in **Headset**.

### Optional SteelSeries wheel

Enable **Headset → Use the SteelSeries ChatMix wheel** for an Arctis 7+, 7P+, 7X+ or 7+ Destiny receiver. The on-screen slider takes over when the wheel is disabled or the receiver is disconnected.

### Settings and background audio

- Choose **System**, **Light** or **Dark** and optionally enable the bundled HyperGlass backdrop. RustyMix follows the rustyfiles accent when available.
- **Close to tray** keeps the mix active after you close the window. Use **Quit** to restore each app’s own volume, including hidden apps.
- Settings and app assignments are saved in `%APPDATA%\rustymix\config.json`.

## Build from source

Install [stable Rust](https://rustup.rs/) and the Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK. From the repository root, run

```powershell
cargo test --locked --workspace
cargo build --release --locked
```

The executable is written to `target\release\rustymix.exe`. See the [release guide](https://github.com/AymericHebert/rustymix/blob/main/docs/releasing.md) for packaging and rustyfiles catalog updates.

## License and credits

Released under the [MIT license](LICENSE). The audio engine and its setup are adapted from [rustyeq](https://github.com/gelenmedya/rustyeq) by Özer Güzel. The window styling and HyperGlass integration use code from [HyperTask](https://github.com/gelenmedya/hypertask) and [rustyfiles](https://github.com/gelenmedya/rustyfiles). The SteelSeries receiver protocol is documented by [HeadsetControl](https://github.com/Sapd/HeadsetControl).
