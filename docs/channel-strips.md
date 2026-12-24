# Channel strips on Windows

Keep headphones on for microphone tests. The new controls are opt-in. Existing app assignments, relative levels, themes and ChatMix settings carry over.

## Send apps to different devices

1. In **Mixer**, click the device under Game, Chat, Media or Aux.
2. Select an output. For example, choose your headset for Game and Chat and your speakers for Media. **Keep app device** leaves the app's own Windows setting in control. **Windows default** follows the Windows default for each role.
3. Drag an app into a strip, or assign an executable in **Apps**. Leave the app's internal device selector on Default. Some apps need to reopen the stream or restart.
4. Use the vertical fader for the group, the small sliders for individual apps, and Master for all playback groups. The mic send is independent.

RustyMix requests Windows per-app playback preferences through the private Windows audio policy interface. This can vary by Windows build. System sounds and processes that Windows cannot identify keep their original routes. Exclusive-mode apps may ignore the preferences. If routing fails, check **Settings → System → Sound → Volume mixer** in Windows.

**Quit** attempts to restore the original output preferences and app volumes for open sessions. Windows can retain a route if the app closed first or RustyMix exited abnormally. Reopen the app with RustyMix running and choose **Keep app device**, or select the app's previous device in Windows. Closing to the tray keeps the mixer active.

## Headset EQ

1. Open **Equalizer → Headset**. If the headset shown is not yours, choose it.
2. Click **Set up headset EQ** and allow the change when Windows asks. The sound stops for a few seconds. An app that stays silent afterwards needs a restart.
3. Move a band, or load a profile for your headphones.

The EQ applies to everything the headset plays. Drag a point on the curve to change its frequency and gain, and use Q and Peak, Low shelf or High shelf for its shape. Boosts past full scale are turned down rather than clipped; lower the preamp if that is audible. **Bypass EQ** compares with and without the filters. **Save copy** keeps the EQ in your library.

**Keep on when RustyMix is closed** covers the headset and the microphone. **Remove headset EQ** takes the engine out and puts the device's previous settings back.

### How it works

Windows can run small effects on the sound of a device. It is how manufacturers add theirs. RustyMix carries such an effect in `rustymix.exe`. The setup copies it to `C:\Program Files\RustyMix`, registers it and enters it for the chosen device; an effect that was already there keeps running before it. The app passes on your settings through a file in `C:\ProgramData\RustyMix`.

Most updates of RustyMix leave the engine alone. When one brings a newer engine, or when a Windows or driver update has taken it out, the page says so and offers to set it up again.

### Limits

- Windows only loads effects signed by Microsoft unless a system setting, `DisableProtectedAudioDG`, is turned on. The setup turns it on, and removing the last device turns it back off. While it is on, some apps with copy-protected audio may refuse to play. Equalizer APO needs the same setting.
- The engine runs inside Windows' audio process, so a fault in it could stop all sound. If that happens, click **Remove headset EQ** and restart the PC.
- Programs that use a device exclusively, through ASIO, or that ask Windows for raw sound bypass Windows' effects, and so the EQ and the noise cancellation.
- Sound with more than eight channels passes unchanged.

### Optional: a separate EQ for one group

Game, Chat, Media and Aux can each have an EQ of their own, but only through a bus: a silent virtual playback device, such as VB-CABLE, that nothing else uses. Pick it as **Bus** and your headset as **Output**; the group's apps are moved to it. This adds roughly 50 to 70 ms. **Share this bus with other strips** uses one device for several groups and needs Windows 11. If Windows does not move an app, set its own output to Default and restart it. The headset EQ applies on top.

## Download profiles

**Profiles → Online → Load AutoEq index** fetches the public [AutoEq results](https://github.com/jaakkopasanen/AutoEq/tree/master/results) from GitHub. Search for your headphone model, click **Download**, select a strip and apply the EQ. The network requests fetch the index and selected filter file. Search stays local. Downloaded and custom EQs remain available under **My library** without a connection.

The bundled FPS focus, Open world, Clear voice, Warm bass, Cinema and Studio voice presets are starting points. AutoEq provides headphone correction. Applying another preset replaces the current EQ. Save a copy before experimenting.

## Microphone noise cancellation

1. Open **Microphone**, choose your microphone and click **Set up the microphone**. Allow the change when Windows asks.
2. In Discord, keep using the same microphone under **User Settings → Voice & Video** and turn off Discord's own noise suppression.

Every program that records from the microphone now gets the processed sound. The strength, noise gate, compressor and EQ apply as you change them. **Test for 10s** lets you hear yourself.

Two stages remove noise: the first takes out what stays the same, such as a fan or hiss, and RNNoise then takes out keyboards and other sounds that are not a voice. A note held for more than about two seconds, as in singing, fades like a fan does. Turn the noise cancellation off for that.

### Without the setup

**Send to** passes the processed microphone to a virtual cable such as [VB-CABLE](https://vb-audio.com/Cable/) instead; select the cable's other end in Discord. The microphone then opens only while an app records from the cable, and RustyMix has to be running. The [RustyMix Microphone driver](../driver/README.md) would do the same but is not signed by Microsoft, so Windows does not load it on a normal PC.

## Hardware verification checklist

The Audio workflow runs the real program on Windows with virtual sound devices. It sets up the engine, measures the EQ, the delay and noise cancellation, removes the engine and compares the registry with before. These still need ears and hardware:

- Route two playing apps to different outputs. Move one across groups, mute, use the wheel, disconnect an output, reconnect and quit. Check the previous Windows preferences.
- Set up the headset EQ, make a large cut and compare with bypass. Check for clicks, delay and changes after a pause, a reconnect and a restart of the PC. Remove it and check that the headset sounds as before.
- Set up the microphone. In a Discord call, listen for a quieter fan, a closed gate in silence and audible speech. Check device mute, the test timeout, app restart and tray quit.
- Load a profile, save a modified copy and reopen offline. Check existing configurations and use a separate test config folder via RUSTYMIX_CONFIG_DIR if desired.
