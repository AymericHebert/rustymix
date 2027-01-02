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

<p align="center">
  <img src="docs/pictures/mixer.png" width="400" alt="The mixer in the dark theme: a slider each for Game, Chat, Media, Aux and the microphone">
  <img src="docs/pictures/mixer-light.png" width="400" alt="The same mixer in the light theme">
</p>

RustyMix is a standalone companion to [rustyfiles](https://github.com/gelenmedya/rustyfiles). Its small window opens above the clock when you click the icon there, and gets out of the way when you click elsewhere.
By default each app keeps its current output. You can select a device for each playback group, adjust the Windows microphone and use ChatMix without installing a driver.

It can also shape the sound:

- **An output EQ** for everything your headset or speakers play, with its own settings for each output: ten bands, [AutoEq](https://github.com/jaakkopasanen/AutoEq) headphone downloads, stereo width and smart volume.
- **A profile for each game**: it plays while the game is in front, and your own comes back afterwards.
- **Microphone noise cancellation** with RNNoise or the stronger DeepFilterNet, echo attenuation, a low cut, a gate that opens for a voice and not for keys, smart gain control, a compressor and an EQ. Discord and games keep using your normal microphone.

Both run inside Windows' own audio engine, with no driver and no virtual cable. Setting them up takes administrator permission once and stops the sound for a few seconds.

See [how it works and its limits](docs/channel-strips.md).

| Equalizer | Microphone |
| --- | --- |
| <img src="docs/pictures/equalizer.png" width="400" alt="Ten bands as a graph, with the numbers of the chosen band below"> | <img src="docs/pictures/microphone.png" width="400" alt="Microphone level, a test to hear yourself, noise cancellation, echo attenuation, noise gate and smart gain control"> |
| **Profiles** | **Apps** |
| <img src="docs/pictures/profiles.png" width="400" alt="Ready-made and saved EQs, and a search for headphones"> | <img src="docs/pictures/apps.png" width="400" alt="Every app with its icon and group, and an eye to hide and mute it"> |
| **Games** | **A game in front** |
| <img src="docs/pictures/games.png" width="400" alt="Games, each with its own profile"> | <img src="docs/pictures/game-equalizer.png" width="400" alt="The equalizer while a game's profile plays, with a button to go back to your own"> |

## Install

1. Open the [latest release](https://github.com/AymericHebert/rustymix/releases/latest) and download the **x64** ZIP for Intel or AMD PCs, or **arm64** for Windows on Arm.
2. Extract the ZIP to a folder you want to keep. Run **rustymix.exe**.
3. Start playing audio in an app to see it in the mixer.

The window opens just above the icon by the clock. Click the icon to open or close it; Escape or a click elsewhere closes it too. If you don't see the icon, look under **^** and drag it onto the taskbar.

When RustyMix appears in the rustyfiles catalog, you can also use **Settings → Add-ons → RustyMix → Install**, then **Open**.

> [!TIP]
> If you use SteelSeries GG, turn off Sonar while RustyMix is running so both mixers don't adjust the same apps.

RustyMix is not signed, so Windows SmartScreen or Defender may warn about it. Each ZIP comes with a `.sha256` file to check your download against.

## Set up your mix

| Task | Where to find it |
| --- | --- |
| Select an output | In **Mixer**, click Game, Chat, Media or Aux and choose its **Output** below. With **Windows default**, the apps follow the output you choose in Windows, also after you quit. |
| Tune your headset | Open **Equalizer → Output** and click **Set up output EQ** once. Then drag a bar in the graph up or down. For exact values, pull a box such as **Gain** sideways, or use the arrow keys on it. |
| Find headphone EQ | Open **Profiles → Online**, search for your headphones and click **Download**, then **Apply**. |
| Give a game its own EQ | Start the game, open **Profiles → Games** and add it under **Choose a program**. Then pick its profile. It plays on the output chosen in **Equalizer** while the game is in front. |
| Use an EQ someone shared | Copy a Sonar share link, text from AutoEq or Equalizer APO, or ten numbers from low to high. Then click **Paste** in **Profiles**. |
| Clean up the mic | Open **Microphone** and click **Set up the microphone** once. |
| Group apps | In **Mixer**, drag an app from under the sliders onto **Game**, **Chat**, **Media** or **Aux**. In **Apps**, choose its group from the list. |
| Adjust volume | Use a group slider to adjust several apps together. Each app keeps its own relative level. |
| Balance game and voice | Drag the **Game – Chat** slider toward the side you want to hear more clearly. Center it to restore both groups to their set levels. |
| Find an app | In **Apps**, search by name or executable and filter by playback, visibility or group. Add an executable such as `game.exe` before it starts. |
| Hide and mute | Click the eye beside an app in **Apps**. Use the **Hidden** filter to bring the app back with its saved volume, even after it closes. |

**Example** — Put Discord in Chat and your game in Game. Move the Game – Chat slider toward Chat to lower the game while keeping your teammates at their current volume. Media and Aux stay unchanged unless you turn those on in **Settings**.

### Optional SteelSeries wheel

Turn on **Settings → Use the SteelSeries ChatMix wheel** for the receiver of an Arctis 7+, 7P+, 7X+ or 7+ Destiny, or of an Arctis Nova 7 or 7X of either generation. The Nova 7 has not been tried on a real headset yet, so please [report](https://github.com/AymericHebert/rustymix/issues) how it goes. The on-screen slider takes over when the wheel is disabled or the receiver is disconnected. The round arrow beside it puts the ChatMix back to the middle. With a wheel that holds until you turn it.

### Settings and background audio

- Choose **System**, **Light** or **Dark**. The accent colour follows rustyfiles when available, otherwise Windows.
- **HyperGlass** puts rustyfiles' glass behind the window. It is part of RustyMix, so there is nothing to install. On a PC that cannot draw it, the window stays plain and Settings says why.
- The mix stays active while the window is closed. Use **Quit**, in Settings or in the icon's menu, to give every open app its own volume back, including hidden ones, and every app its own output.
- **Let rustydeck control RustyMix** puts this mixer on an iPad, through [rustydeck](https://github.com/AymericHebert/rustydeck) 0.9.0 or newer on the same PC. Only programs of your own Windows account on this PC can connect, and nothing goes over the network. Turn it off to keep them out.
- Settings and app assignments are saved in `%APPDATA%\rustymix\config.json`. If that file cannot be read, RustyMix starts with fresh settings and keeps the old file beside it as `config.unread.json`.
- An app that keeps putting back a volume of its own is left at it for a while, and **Apps** says so. Moving its slider tries again.
- SteelSeries Sonar is not listed and keeps its own volume and output. The Mixer tells you when it runs too, because two mixers undo each other's work.
- A game's profile waits ten seconds before it gives way to your own EQ, so a quick look at a chat changes nothing. If you change the EQ during a game, **Equalizer** asks whether to keep that for the game.
- RustyMix goes online only when you open **Profiles → Online** or download from it (AutoEq, on GitHub), or paste a Sonar link (SteelSeries' server).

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

Released under the [MIT license](LICENSE). The audio engine and its setup are adapted from [rustyeq](https://github.com/gelenmedya/rustyeq) by Özer Güzel. The window styling uses code from [HyperTask](https://github.com/gelenmedya/hypertask) and [rustyfiles](https://github.com/gelenmedya/rustyfiles), and HyperGlass is rustyfiles' own glass engine. The font in builds for Linux is [Figtree](https://github.com/erikdkennedy/figtree), under the [SIL Open Font License](assets/fonts/OFL.txt). Noise cancellation uses [nnnoiseless](https://github.com/jneem/nnnoiseless), a Rust version of [RNNoise](https://github.com/xiph/rnnoise), and [DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) by Hendrik Schröter, run by [dfn3_rs](https://github.com/TanixLu/dfn3_rs). [Earshot](https://github.com/pykeio/earshot) by Carson M. tells a voice from other sounds. The SteelSeries receiver protocol is documented by [HeadsetControl](https://github.com/Sapd/HeadsetControl). Telling which app a web page inside it belongs to, staying out of Sonar's way, the profiles for games, reading a pasted EQ and the Nova 7 receivers follow [BaseDeck](https://github.com/OverbuiltWorks/BaseDeck).
