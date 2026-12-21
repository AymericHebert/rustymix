# rustymix

A [rustyfiles](https://github.com/gelenmedya/rustyfiles) add-on that does what SteelSeries Sonar's mixer does, without the EQ and without its virtual sound devices:

- every app goes in **Game**, **Chat**, **Media** or **Aux**;
- each category has its own volume and mute, and each app its own volume inside its category;
- the **ChatMix** slider balances Game against Chat on any Windows headset or speakers. A compatible SteelSeries wheel is optional.

![rustymix in dark](docs/screenshot.png)

## Looks like rustyfiles

The window is drawn the way rustyfiles draws its own: gpui-kit on rustyfiles' fork of GPUI, with **HyperGlass** (rustyfiles' live glass, the `rf-glass` engine) behind it. It wears rustyfiles' palette and its accent (the colour chosen in rustyfiles' Settings, else your Windows accent). The glass follows rustyfiles' Settings › HyperGlass (frost, tint, refraction, saturation, surface). HyperGlass is built in on Windows. If it can't start, the window uses its standard backdrop and the switch stays available in Settings.

Light or dark is rustymix's own choice, in the title bar and in Settings: **System** (follows Windows' light or dark mode), **Light** or **Dark**.

![rustymix's Settings in light](docs/screenshot-light.png)

## How it works

Windows already gives every app its own volume (the one its volume mixer shows). rustymix sets each app's volume to

```
category volume × wheel × the app's own volume
```

That's why it needs no driver, no administrator rights and no virtual devices. Every app keeps playing on the output it already uses. Apps are matched by their program file (`discord.exe`). Voice apps start in Chat; music players and browsers start in Media; Windows' system sounds start in Aux; everything else goes to Game (you can change this in Settings). Drag an app to another column to move it, or add a game under **Apps** before you start it.

If you move an app's volume in Windows' own volume mixer, rustymix takes that as the app's new volume instead of fighting it.

### Search and hide apps

In **Apps**, search by name or executable and filter by playback, visibility, or category. Turn on **Hidden** to silence an app and remove it from the Mixer. The **Hidden** filter lists it even after it closes. Turn off **Hidden** to restore its mix. Hiding persists across launches. Quitting rustymix restores Windows session volumes, including those of hidden apps.

### The wheel

Enable **Headset › Use the SteelSeries ChatMix wheel** for Arctis 7+, 7P+, 7X+ or 7+ Destiny receivers. When the wheel is off or disconnected, the on-screen slider takes over.

On the Arctis 7+ the ChatMix wheel doesn't mix anything itself. It only reports where it is, and the mixing is left to software (that's why SteelSeries needs Sonar for it). rustymix asks the wireless dongle for its status ten times a second (`00 b0`; byte 4 is the Game level, byte 5 the Chat level, each 0–100) and applies them to Game and Chat. This request only reads: nothing is written to the headset. The protocol is as documented by [HeadsetControl](https://github.com/Sapd/HeadsetControl); no code is taken from it.

By default the wheel only moves Game and Chat, like Sonar. Settings can make its Game side lower Media and Aux too.

## Using it

Install it from rustyfiles' **Settings › Add-ons** and press **Open**. The **Mixer** page has the ChatMix strip and the four categories; drag an app onto another category to move it. **Apps** lists every app with its category (add a game there before you start it), **Headset** shows the wheel and the battery, **Settings** has the theme and starting with Windows. Closing the window keeps rustymix running in the notification area: that is where the wheel keeps working. Click the icon to bring the window back. **Quit** (in the window or the icon's menu) gives every app back its own volume, without the categories and the wheel, before it ends.

**Don't run Sonar at the same time.** Sonar would mix the same apps a second time. SteelSeries GG can stay installed and running with Sonar turned off.

Settings are kept in `%APPDATA%\rustymix\config.json`.

## Building

```
cargo build --release
```

It pins the same versions of gpui-kit, rustyfiles' GPUI fork (`rf-gpui`) and `rf-glass` as HyperTask, in `Cargo.toml`'s `[patch.crates-io]`; move them together when rustyfiles moves.

The window also builds and runs on Linux with made-up apps (`RUSTYMIX_DEMO_WHEEL=1` adds a pretend headset), for working on the interface. There it has a plain background: HyperGlass, the audio engine, the headset reader and the notification-area icon are Windows-only. `RUSTYMIX_CONFIG_DIR` and `RUSTYFILES_CONFIG_DIR` point both programs' settings at a test folder.

Push a tag `vX.Y.Z` (matching `Cargo.toml`) to publish the zips rustyfiles installs; the release notes list each zip's SHA-256 and size for `addons.json`.

## Licence

MIT. The palette, accent, glass and settings-reading code comes from [HyperTask](https://github.com/gelenmedya/hypertask) (MIT), which takes it from rustyfiles.
