# mixwheel

A [rustyfiles](https://github.com/gelenmedya/rustyfiles) add-on that does what SteelSeries Sonar's mixer does, without the EQ and without its virtual sound devices:

- every app goes in **Game**, **Chat**, **Media** or **Aux**;
- each category has its own volume and mute, and each app its own volume inside its category;
- the **ChatMix wheel of a SteelSeries Arctis 7+** (also 7P+, 7X+ and the Destiny edition) balances Game against Chat. Without the headset, the same balance is a slider on screen.

![mixwheel](docs/screenshot.png)

## How it works

Windows already gives every app its own volume (the one its volume mixer shows). mixwheel sets each app's volume to

```
category volume × wheel × the app's own volume
```

That's why it needs no driver, no administrator rights and no virtual devices. Every app keeps playing on the output it already uses, the Arctis 7+ included. Apps are matched by their program file (`discord.exe`). Voice apps start in Chat; music players and browsers start in Media; Windows' system sounds start in Aux; everything else goes to Game (you can change this in Settings). Drag an app to another column to move it, or add a game under **Apps** before you start it.

If you move an app's volume in Windows' own volume mixer, mixwheel takes that as the app's new volume instead of fighting it.

### The wheel

On the Arctis 7+ the ChatMix wheel doesn't mix anything itself. It only reports where it is, and the mixing is left to software (that's why SteelSeries needs Sonar for it). mixwheel asks the wireless dongle for its status ten times a second (`00 b0`; byte 4 is the Game level, byte 5 the Chat level, each 0–100) and applies them to Game and Chat. This request only reads: nothing is written to the headset. The protocol is as documented by [HeadsetControl](https://github.com/Sapd/HeadsetControl); no code is taken from it.

By default the wheel only moves Game and Chat, like Sonar. Settings can make its Game side lower Media and Aux too.

## Using it

Install it from rustyfiles' **Settings › Add-ons** and press **Open**. Closing the window keeps mixwheel running in the notification area: that is where the wheel keeps working. Click the icon to bring the window back. **Quit** (in the window or the icon's menu) gives every app back its own volume, without the categories and the wheel, before it ends.

Settings can start it with Windows, straight into the notification area.

**Don't run Sonar at the same time.** Sonar would mix the same apps a second time. SteelSeries GG can stay installed and running with Sonar turned off.

Settings are kept in `%APPDATA%\mixwheel\config.json`.

## Building

```
cargo build --release
```

The window also builds and runs on Linux with made-up apps (`MIXWHEEL_DEMO_WHEEL=1` adds a pretend headset), for working on the interface. The audio engine, the headset reader and the notification-area icon are Windows-only.

Push a tag `vX.Y.Z` (matching `Cargo.toml`) to publish the zips rustyfiles installs; the release notes list each zip's SHA-256 and size for `addons.json`.

## Licence

MIT
