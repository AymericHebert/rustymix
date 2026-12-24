# Channel strips on Windows

Start at low volume. Keep headphones on for microphone tests. The new controls are opt-in. Existing app assignments, relative levels, themes and ChatMix settings carry over.

## Send apps to different devices

1. In **Mixer**, click the device under Game, Chat, Media or Aux.
2. Select an output. For example, choose your headset for Game and Chat and your speakers for Media. **Keep app device** leaves the app's own Windows setting in control. **Windows default** follows the Windows default for each role.
3. Drag an app into a strip, or assign an executable in **Apps**. Leave the app's internal device selector on Default. Some apps need to reopen the stream or restart.
4. Use the vertical fader for the group, the small sliders for individual apps, and Master for all playback groups. The mic send is independent.

RustyMix requests Windows per-app playback preferences through the private Windows audio policy interface. This can vary by Windows build. System sounds and processes that Windows cannot identify keep their original routes. Exclusive-mode apps may ignore the preferences. If routing fails, check **Settings → System → Sound → Volume mixer** in Windows.

**Quit** attempts to restore the original output preferences and app volumes for open sessions. Windows can retain a route if the app closed first or RustyMix exited abnormally. Reopen the app with RustyMix running and choose **Keep app device**, or select the app's previous device in Windows. Closing to the tray keeps the mixer active.

## Per-app EQ beta on Windows 11

Game and Chat can use different EQ curves even when both play through the same headphones. You need one silent playback bus for audible results. Checking the meters needs no additional device. The beta is off by default.

### Try it without a cable

1. Play audio from two apps. In **Mixer**, put one in **Game** and the other in **Chat**.
2. Open **Equalizer → Game**. Leave **Bus** off, keep the existing output and enable **Per-app EQ · beta**. Repeat for Chat.
3. The rows below the switch show the app, Windows process ID (PID) and peak after processing. With a steady source, lower Game’s preamp by 12 dB and compare with **Bypass EQ**. Only Game’s processed meter should change. **Meter only** leaves the original playback audible. It never plays a second copy.

### Hear the separate profiles on one headset

1. Reserve one silent playback device such as **CABLE Input** from VB-CABLE. Keep it separate from the Windows default and any microphone send. Turn off cable monitoring. Never use the cable's recording end as a chat input while it carries playback audio.
2. Choose your headphones as **Output** on both strips. With **Per-app EQ · beta** enabled on both, select the same **Bus** on each. Media and Aux can share it too. Every strip on the shared bus must opt in.
3. Leave the output selector in each app on **Default**. Wait for **Live EQ** on each row. Windows may need the app to restart. If the status stays on **Waiting for bus**, check the app’s device in Windows Volume mixer and confirm the app uses shared mode.
4. Start at low volume. Change the Game curve and compare with **Bypass EQ** while Chat continues. Check volume, mute and ChatMix. To stop, switch **Bus** off on each strip, then disable **Per-app EQ · beta**. The normal mixer and dedicated bus mode remain available.

**Why a bus is needed.** Windows process loopback gives RustyMix a copy of an app’s audio. Playing that copy back on top of the original would produce doubled sound. The silent device receives the original, while RustyMix plays the processed copy on the headphones. The microphone still needs a separate route.

**Limits.** The beta follows an executable’s active process tree. Separate tabs, voices or game sounds in a single process cannot be split. RustyMix skips system sounds, ambiguous sessions, overlapping active trees and simultaneous outputs on one PID. It handles up to eight active playback processes. A bus handoff may cause a short gap. Exclusive streams, protected content and fixed app outputs may bypass processing or produce silence. If audio disappears, set Bus to Off, disable the beta and restore the app output in Windows. Quit RustyMix from the tray to restore saved routes.

### How the proof of concept works

[Windows SFX](https://learn.microsoft.com/windows-hardware/drivers/audio/audio-processing-object-architecture) gets a stream before mixing. Its [initialization data](https://learn.microsoft.com/windows/win32/api/audioengineextensionapo/ns-audioengineextensionapo-apoinitsystemeffects3) has no documented owner PID. The beta gets that identity from the Windows audio session and uses [process loopback](https://learn.microsoft.com/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) for that owner. RustyMix hosts the Windows IAudioProcessingObjectRT interface privately on each worker, with independent filter history, 48 kHz stereo and 10 ms blocks. It never registers a system effect, changes protected audio settings or saves captured audio. The beta does not require the RustyMix microphone driver.

The Windows tests exercise the real-time COM interface with independent profiles. On Windows build 20348 or newer, run `cargo test --locked process_loopback_smoke -- --ignored` with Windows Audio running to open a capture client on the test process itself. This checks activation, startup and shutdown. Listening tests on a Windows PC are still needed for device switching, level changes, app restarts, latency and audible isolation.

## Process a playback group with a dedicated bus

Windows session volume controls do not expose individual audio samples. With Per-app EQ off, use one unused virtual playback device per processed group, such as the playback end of an installed virtual audio cable. RustyMix does not install a driver. Direct device choice, volume and ChatMix work without a cable.

1. Set the group's **Output** to your actual headphones or speakers, or Windows default.
2. Click the strip's profile to open **Equalizer**. Set **Bus** to the dedicated virtual playback endpoint. Leave that endpoint off the Windows default and disable any other monitoring of the cable. Use 48 kHz stereo where supported.
3. RustyMix routes the group to that bus, captures its shared mix with WASAPI loopback and plays the processed result on the output. **Processing** means the bridge opened. If you hear unprocessed sound, check the app actually switched to the bus. Keep other apps off this bus because everything on it is processed.
4. Select or drag a band to change frequency and gain. Use Q and Peak, Low shelf or High shelf to shape the filter. The curve includes preamp and all ten filters. Handles represent individual band gains. Lower preamp if boosts cause clipping. **Bypass EQ** leaves stereo width, volume boost and smart volume active. **Save copy** stores the EQ locally.
5. To return to direct routing, set **Bus** to **Off**. If a bus fails to open RustyMix attempts direct routing. A missing final output can restore the previous app route.

Stereo width changes the left/right difference signal. Smart volume uses linked stereo compression. This version has no virtual surround renderer. Processing introduces buffering and can add latency.

## Download profiles

**Profiles → Online → Load AutoEq index** fetches the public [AutoEq results](https://github.com/jaakkopasanen/AutoEq/tree/master/results) from GitHub. Search for your headphone model, click **Download**, select a strip and apply the EQ. The network requests fetch the index and selected filter file. Search stays local. Downloaded and custom EQs remain available under **My library** without a connection.

The bundled FPS focus, Open world, Clear voice, Warm bass, Cinema and Studio voice presets are starting points. AutoEq provides headphone correction. Applying another preset replaces the current EQ. Save a copy before experimenting.

## Set up a microphone

1. In **Microphone**, select a physical input. With no send configured, the Mixer mic strip controls the selected Windows device. During a test or with a send selected it controls only the processed send. The Windows mic slider and **Mute device** affect all apps using that device. These are explicit system changes and remain in effect when RustyMix quits.
2. With headphones selected as your Windows default, use **Test for 10s** to hear the processed mic. The test temporarily redirects the send to the default output. It stops automatically and resumes the configured send. No recording is saved.
3. Adjust the send level, RNNoise strength, noise gate, compressor and mic EQ. **Mute send** stops the RustyMix stream only. Apps recording the physical device directly still hear that device.
4. For a third-party cable, select the playback end of a separate virtual cable under **Send to**. Choose its corresponding recording end in Discord, OBS or your call app. Never send the mic to speakers or back into its own recording path. RustyMix cannot identify every third-party cable pair.
5. Set **Send to** to **Off** to stop forwarding. A saved send resumes on launch, including when running in the tray. If a stream will not open, check Windows desktop mic permission, cable availability and shared-mode format.

## Discord input

The optional [RustyMix driver](../driver/README.md) creates a Windows recording device. The app alone cannot create this device. The current driver build is unsigned and is not ready for normal installation.

Once a signed driver is installed, choose your physical microphone as **Input** and **RustyMix Microphone** under **Send to**. In Discord, open **User Settings → Voice & Video → Input Device** and select the recording device shown in RustyMix. Leave Discord output on your headset. Use Discord’s mic test and try disabling Discord noise suppression while tuning RNNoise.

By default the physical mic stream and effects worker open when Windows reports an active recording session on the virtual microphone. Detection runs once per second. If the app stays on **Waiting for a recording app** during a call, **Always stream** keeps processing active even in the tray. Mute or disable the send to stop it. Any recording app with microphone access can listen and any app playing to Mic Feed can contribute audio. Keep the feed off your default outputs. The native pair is reserved for the mic and cannot be used as a playback EQ bus.

**Using an existing VB-CABLE instead** — select **CABLE Input** in RustyMix under **Send to** and **CABLE Output** as Discord’s input. Cable processing runs continuously while the send is enabled. If Discord does not list it, check **Windows Settings → System → Sound → Input**, allow desktop apps under **Privacy & security → Microphone**, then fully quit and reopen Discord.

## Hardware verification checklist

- Route two playing apps to different outputs. Move one across groups, mute, use the wheel, disconnect an output, reconnect and quit. Check the previous Windows preferences.
- Send a game through one dedicated bus. Compare EQ bypass with a large cut. Check headphones and speakers for doubled sound, clicks, latency and changes after an idle period.
- Verify the physical mic and processed cable independently. Listen for a quieter fan with RNNoise, a closed gate in silence and audible speech. Check send mute, device mute, test timeout, app restart and tray quit.
- Load a profile, save a modified copy and reopen offline. Check existing configurations and use a separate test config folder via RUSTYMIX_CONFIG_DIR if desired.
