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

It can also shape the sound:

- **An output EQ** for everything your headset or speakers play, with its own settings for each output: ten bands, [AutoEq](https://github.com/jaakkopasanen/AutoEq) headphone downloads, stereo width and smart volume.
- **Microphone noise cancellation** with RNNoise, a gate, a compressor and an EQ. Discord and games keep using your normal microphone.

Both run inside Windows' own audio engine, with no driver and no virtual cable. Setting them up takes administrator permission once and stops the sound for a few seconds.

See [how it works and its limits](docs/channel-strips.md).

## Install

1. Open the [latest release](https://github.com/AymericHebert/rustymix/releases/latest) and download the **x64** ZIP for Intel or AMD PCs, or **arm64** for Windows on Arm.
2. Extract the ZIP to a folder you want to keep. Run **rustymix.exe**.
3. Start playing audio in an app to see it in the mixer.

When RustyMix appears in the rustyfiles catalog, you can also use **Settings → Add-ons → RustyMix → Install**, then **Open**.

> [!TIP]
> If you use SteelSeries GG, turn off Sonar while RustyMix is running so both mixers don't adjust the same apps.

RustyMix is not signed, so Windows SmartScreen or Defender may warn about it. Each ZIP comes with a `.sha256` file to check your download against.

## Set up your mix

| Task | Where to find it |
| --- | --- |
| Select an output | Click the device in Game, Chat, Media or Aux. With **Windows default**, the apps follow the output you choose in Windows, also after you quit. |
| Tune your headset | Open **Equalizer → Output** and click **Set up output EQ** once. Then drag a bar in the graph up or down. |
| Find headphone EQ | Open **Profiles → Online**, search for your headphones and click **Download**, then **Apply to Output**. |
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

- Choose **System**, **Light** or **Dark**. The mark around what the keyboard is on follows the rustyfiles accent when available, otherwise Windows’ own.
- **Close to tray** keeps the mix active after you close the window. Use **Quit** to give every open app its own volume back, including hidden ones, and every app its own output.
- Settings and app assignments are saved in `%APPDATA%\rustymix\config.json`.

## Uninstall

Open **Settings → Uninstall…** and click **Uninstall now**. If the output EQ or the microphone is set up, Windows asks for permission once and the sound stops for a few seconds. RustyMix then closes and deletes itself. Delete the ZIP you downloaded yourself.

If the window does not open, quit RustyMix from the notification area and run `rustymix.exe --uninstall`, which does the same without asking first. If you have already deleted the program, download it again and uninstall from there.

| What RustyMix adds | Where | When |
| --- | --- | --- |
| The program, `README.md` and `LICENSE` | The folder you extracted | Always |
| Settings, saved EQs and profiles | `%APPDATA%\rustymix` | Always |
| Start with Windows | `rustymix` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | If you turn it on |
| Volume and output of each app | Windows' own Volume mixer | While apps play |
| The audio engine, one DLL | `C:\Program Files\RustyMix` | With the output EQ or the microphone set up |
| The settings the engine reads | `C:\ProgramData\RustyMix` | The same |
| The engine's registration and notes for undoing it | `HKLM\SOFTWARE\RustyMix`, and the class `{2A6E2BC9-93FD-4334-AE31-7BD13D26A7F7}` in `HKLM\SOFTWARE\Classes\CLSID` and `…\AudioEngine\AudioProcessingObjects` | The same |
| An entry in the effects of the output and the microphone | `FxProperties` of the device in `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio` | The same |
| `DisableProtectedAudioDG` | `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Audio` | The same, unless it was on already |

There is no driver, no service and no scheduled task. Uninstalling removes all of the above and puts back what was there before, with these exceptions:

- An app that is closed at that moment can keep the volume RustyMix last gave it. The uninstaller names those apps, so you can open them first. You can also change it in Windows under **System → Sound → Volume mixer**.
- `DisableProtectedAudioDG` stays on if Equalizer APO or rustyeq is installed, because they need it too.
- On PCs where even an administrator may not change a device's effects, the setup gives administrators that right, and they keep it.
- Settings of other Windows accounts that used RustyMix stay in their `%APPDATA%\rustymix`.
- A virtual cable such as VB-CABLE is a separate program with its own uninstaller.

## Build from source

Install [stable Rust](https://rustup.rs/) and the Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK. From the repository root, run

```powershell
cargo test --locked --workspace
cargo build --release --locked
```

The executable is written to `target\release\rustymix.exe`. See the [release guide](https://github.com/AymericHebert/rustymix/blob/main/docs/releasing.md) for packaging and rustyfiles catalog updates.

## License and credits

Released under the [MIT license](LICENSE). The audio engine and its setup are adapted from [rustyeq](https://github.com/gelenmedya/rustyeq) by Özer Güzel. The window styling uses code from [HyperTask](https://github.com/gelenmedya/hypertask) and [rustyfiles](https://github.com/gelenmedya/rustyfiles). The letters are [Figtree](https://github.com/erikdkennedy/figtree), under the [SIL Open Font License](assets/fonts/OFL.txt). The SteelSeries receiver protocol is documented by [HeadsetControl](https://github.com/Sapd/HeadsetControl).
