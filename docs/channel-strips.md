# Channel strips on Windows

Keep headphones on for microphone tests. The new controls are opt-in. Existing app assignments, relative levels, themes and ChatMix settings carry over.

## Send apps to different devices

1. In **Mixer**, click the device under Game, Chat, Media or Aux.
2. Select an output. For example, choose your headset for Game and Chat and your speakers for Media. **Keep app device** leaves the app's own Windows setting in control. **Windows default** follows the Windows default for each role.
3. Drag an app into a strip, or assign an executable in **Apps**. Leave the app's internal device selector on Default. Some apps need to reopen the stream or restart.
4. Use the vertical fader for the group, the small sliders for individual apps, and Master for all playback groups. The mic send is independent.

RustyMix requests Windows per-app playback preferences through the private Windows audio policy interface. This can vary by Windows build. System sounds and processes that Windows cannot identify keep their original routes. Exclusive-mode apps may ignore the preferences. If routing fails, check **Settings → System → Sound → Volume mixer** in Windows.

**Quit** attempts to restore the original output preferences and app volumes for open sessions. Windows can retain a route if the app closed first or RustyMix exited abnormally. Reopen the app with RustyMix running and choose **Keep app device**, or select the app's previous device in Windows. Closing to the tray keeps the mixer active.

## Equalizer

Open **Equalizer**, choose a group and move a band. Every app in the group is processed on the device it already plays on, and groups on one headset stay independent. Nothing to install. Needs Windows 11 (or Windows Server 2022, build 20348).

Drag a point on the curve to change its frequency and gain, and use Q and Peak, Low shelf or High shelf for its shape. Boosts past full scale are turned down rather than clipped; lower the preamp if that is audible. **Bypass EQ** compares with and without the filters. **Save copy** keeps the EQ in your library. Choose a flat EQ with width, boost and smart volume off to stop processing altogether.

### How it works

Windows gives RustyMix a copy of one app's sound ([process loopback](https://learn.microsoft.com/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/)). RustyMix turns the app itself down by 180 dB, turns the copy up by as much, applies the EQ and plays it. Windows mixes in 32-bit floating point, so nothing is lost on the way. The volume you see in Windows' mixer is not touched by this.

Windows remembers the lowered level for an app. RustyMix puts it back when the EQ goes flat, the app closes, you quit, or Windows signs out. A second small `rustymix.exe` puts it back if the mixer crashes or is ended in Task Manager. If an app is ever silent without RustyMix running, for example after a power cut or after unplugging a headset mid-song, start RustyMix once.

### Limits

- **Sharing or recording a single app's sound**, such as an app window in Discord or OBS *Application Audio Capture*, picks up the lowered app, so viewers hear nothing. Capture the whole screen or desktop audio, set that group flat, or use a bus (below).
- The copy is stereo. For virtual surround, keep the group flat or let the game render it.
- Processing adds 50 to 70 ms, usually 51 (measured with virtual devices; it varies from one start to the next). Keep a group flat when timing matters more than its sound.
- One program is one stream: browser tabs cannot be split. System sounds, exclusive-mode and protected streams, and a launcher whose child also plays sound are left alone. Up to eight apps are processed at a time.

### Optional: a bus

A silent virtual playback device lets apps keep their full level, for programs that capture one app. In **Equalizer**, pick it as **Bus** and your headset as **Output**; the group's apps are moved to it. **Share this bus with other strips** uses one device for several groups. Keep it off the Windows default and separate from the microphone's cable. If Windows does not move an app, set its own output to Default and restart it.

## Download profiles

**Profiles → Online → Load AutoEq index** fetches the public [AutoEq results](https://github.com/jaakkopasanen/AutoEq/tree/master/results) from GitHub. Search for your headphone model, click **Download**, select a strip and apply the EQ. The network requests fetch the index and selected filter file. Search stays local. Downloaded and custom EQs remain available under **My library** without a connection.

The bundled FPS focus, Open world, Clear voice, Warm bass, Cinema and Studio voice presets are starting points. AutoEq provides headphone correction. Applying another preset replaces the current EQ. Save a copy before experimenting.

## Microphone noise cancellation

Discord, OBS and games record from a Windows recording device, and only a signed driver can add one. The free [VB-CABLE](https://vb-audio.com/Cable/) (donationware) provides it.

1. Run the VB-CABLE setup as administrator and restart Windows. If your sound output changed to the cable, set it back to your headset.
2. In **Microphone**, click **Turn on noise cancellation**. This selects your microphone, sends it to the cable and enables RNNoise.
3. In Discord, open **User Settings → Voice & Video → Input Device**, select **CABLE Output** and turn off Discord's own noise suppression.

Use **Test for 10s** to hear yourself. The strength, noise gate, compressor and EQ apply as you change them. **Mute send** silences only the processed microphone; **Mute device** mutes it for every app.

Two stages remove noise: the first takes out what stays the same, such as a fan or hiss, and RNNoise then takes out keyboards and other sounds that are not a voice. A note held for more than about two seconds, as in singing, fades like a fan does. Turn the suppression off for that.

The physical microphone opens only while an app records from the cable, checked once per second. **Always stream** keeps it open. RustyMix must be running, in the tray is enough, or the cable is silent. Never send the microphone to speakers.

The [RustyMix Microphone driver](../driver/README.md) would replace VB-CABLE but is not signed by Microsoft, so Windows does not load it on a normal PC.

## Hardware verification checklist

The Audio workflow runs the real program on Windows with virtual sound devices and measures the EQ, the delay, noise cancellation and what is left behind after a crash or sign-out. These still need ears and hardware:

- Route two playing apps to different outputs. Move one across groups, mute, use the wheel, disconnect an output, reconnect and quit. Check the previous Windows preferences.
- Put a large cut on a game's EQ. Compare with bypass. Check for doubled sound, clicks, delay and changes after a pause.
- Verify the physical mic and processed cable independently. Listen for a quieter fan with RNNoise, a closed gate in silence and audible speech. Check send mute, device mute, test timeout, app restart and tray quit.
- Load a profile, save a modified copy and reopen offline. Check existing configurations and use a separate test config folder via RUSTYMIX_CONFIG_DIR if desired.
