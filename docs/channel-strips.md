# Channel strips on Windows

Keep headphones on for microphone tests. The new controls are opt-in. Existing app assignments, relative levels, themes and ChatMix settings carry over.

## Send apps to different devices

1. In **Mixer**, click Game, Chat, Media or Aux, then the **Output** below.
2. Select an output. For example, choose your headset for Game and Chat and your speakers for Media. **App device** leaves the app's own Windows setting in control: an app that is set to a device in the Windows Volume mixer stays there. **Windows default** removes that setting for good, so that the app follows the Windows default for each role, also after you quit.
3. Drag an app from below onto another group, or assign an executable in **Apps**. Leave the app's internal device selector on Default. Some apps need to reopen the stream or restart.
4. Use the vertical fader for the group, the slider below for the app chosen there, and Master for all playback groups. The mic send is independent.

RustyMix requests Windows per-app playback preferences through the private Windows audio policy interface. This can vary by Windows build. System sounds and processes that Windows cannot identify keep their original routes. Exclusive-mode apps may ignore the preferences. If routing fails, check **Settings → System → Sound → Volume mixer** in Windows.

**Quit** gives every app the output back that was chosen for it in Windows before, or none (always after **Windows default**), so that it follows Windows’ output again. That includes apps that were closed in the meantime. For those, RustyMix has to clear all such choices in Windows and make them again; one that you made in Windows yourself for an app that is closed just then returns when Windows starts again. Open apps also get their own volume back. If RustyMix was ended by force, start it and quit it. Closing to the tray keeps the mixer active, and with it the outputs of the groups.

## Output EQ

1. Open **Equalizer → Output**. If the device shown is not your headset, choose it.
2. Click **Set up output EQ** and allow the change when Windows asks. The sound stops for a few seconds. An app that stays silent afterwards needs a restart.
3. Move a band, or load a profile for your headphones.

The EQ applies to everything the device plays. Game, Chat, Media and Aux have their own volume and output, but share the EQ of the output they play on.

Each output has its own EQ. Choose another one in **Equalizer → Output** and set it up the same way; the first keeps its own, and both work at the same time. The list marks those that are set up with **EQ**. An output you choose for the first time starts with a copy of the EQ you had before. Choosing an output here does not change where apps play.

Drag a bar to change its gain, and use the boxes below for its exact frequency, gain, Q and shape. Pull a box sideways, or use the arrow keys on it. Boosts past full scale are turned down rather than clipped; lower the preamp if that is audible. **Bypass EQ** compares with and without the filters. **Save copy** keeps the EQ in your library.

Click **On** at the top right for the rest. **Keep on when closed** covers all outputs and the microphone. **Remove output EQ** takes the engine out of the output shown and puts its previous settings back. Other outputs and the microphone are left alone, and RustyMix remembers the EQ in case you set it up again.

### How it works

Windows can run small effects on the sound of a device. It is how manufacturers add theirs. RustyMix carries such an effect in `rustymix.exe`. The setup copies it to `C:\Program Files\RustyMix`, registers it and enters it for the chosen device; an effect that was already there keeps running before it. The app passes on your settings through a file in `C:\ProgramData\RustyMix`.

Most updates of RustyMix leave the engine alone. When one brings a newer engine, or when a Windows or driver update has taken it out, the page says so and offers to set it up again.

### Limits

- Windows only loads effects signed by Microsoft unless a system setting, `DisableProtectedAudioDG`, is turned on. The setup turns it on, and removing the last device turns it back off. While it is on, some apps with copy-protected audio may refuse to play. Equalizer APO needs the same setting.
- The engine runs inside Windows' audio process, so a fault in it could stop all sound. If that happens, click **Remove output EQ** and restart the PC.
- Programs that use a device exclusively, through ASIO, or that ask Windows for raw sound bypass Windows' effects, and so the EQ and the noise cancellation.
- Sound with more than eight channels passes unchanged.

## Download profiles

**Profiles → Online → Load AutoEq index** fetches the public [AutoEq results](https://github.com/jaakkopasanen/AutoEq/tree/master/results) from GitHub. Search for your headphone model, click **Download**, choose **Output** or **Input** and apply the EQ. The network requests fetch the index and selected filter file. Search stays local. Downloaded and custom EQs remain available under **My library** without a connection.

The bundled FPS focus, Open world, Clear voice, Warm bass, Cinema and Studio voice presets are starting points. AutoEq provides headphone correction. Applying another preset replaces the current EQ. Save a copy before experimenting.

## Microphone noise cancellation

1. Open **Microphone**, choose your microphone and click **Set up the microphone**. Allow the change when Windows asks.
2. In Discord, keep using the same microphone under **User Settings → Voice & Video** and turn off Discord's own noise suppression.

Every program that records from the microphone now gets the processed sound. The strength, echo attenuation, low cut, noise gate, smart gain control, compressor and EQ apply as you change them. **Test** lets you hear yourself, as loud as **Test volume** says, until you click **Stop test** or the window closes; others never hear that.

Three stages remove noise: the first turns down short clicks, such as keys, the second takes out what stays the same, such as a fan or hiss, and RNNoise then takes out other sounds that are not a voice. Together they delay the microphone by 40 ms. Keys get much quieter between words, but some of them can still be heard while you speak. Moving the microphone closer to your mouth and away from the keyboard helps most. A note held for more than about two seconds, as in singing, fades like a fan does. Turn the noise cancellation off for that.

**DeepFilterNet** cancels noise with a larger neural network, in the place of those three stages. It takes out far more of keys and other sudden sounds, also while you speak. **Suppression** still says how much: at less than 100% it leaves some of the noise in, so use 90 to 100% against keys. The delay stays 40 ms. It uses about three times as much of the processor as the usual way, some 3% of one core. It needs a processor with AVX2, as most from Intel and AMD of the last ten years have; on others the switch is not there. Everything else on the page works with it, though you may need less echo attenuation.

The **noise gate** opens for a voice above the **Threshold**, and stays shut for keys and bumps. A small neural network, [Earshot](https://github.com/pykeio/earshot), tells the two apart. It hears each sound 40 ms before the gate has to open, and it needs up to 110 ms to be sure. So that the start of a word is not cut off, a sound that is about as loud as your voice and longer than a click opens the gate before that. A long bang as loud as your voice therefore gets through. While you go on speaking the gate stays open down to 12 dB below the threshold, and for 0.2 seconds after. If words are still cut off, lower the threshold. A sound that goes on for half a second without a break, such as a hum, a whistle or a fan, opens it by its loudness alone, so that nobody is silent because of a wrong guess. Without noise cancellation or echo attenuation the gate and smart gain control delay the microphone by the same 40 ms.

**Low cut** takes away what is below 80 Hz, such as the rumble of a desk or steps. No voice is that deep.

**Echo attenuation** softens the echo of the room: what the walls send back later than 50 ms after your voice. It cannot remove the sound of loudspeakers from the microphone, because it does not know what they play. Use headphones for that, or Discord's echo cancellation.

**Smart gain control** brings your voice to the **Loudness** you choose, by up to 24 dB up or down. It finds your voice within the first word and settles in the first few seconds of speech. After that it stays still while your sentences rise and fall, and moves slowly only when your voice as a whole is more than 3 dB louder or quieter. When you lean back or come closer, by more than 6 dB, it follows within about three seconds of speech. It only listens to a voice, so neither a pause nor typing turns the noise up, and it never makes the noise in your pauses louder than -45 dB: far from the microphone in a loud room your voice stays quieter instead. The compressor works on single syllables instead, and the two go together. Turn off Discord's automatic gain control while you use it.

### Without the setup

**Send to** passes the processed microphone to a virtual cable such as [VB-CABLE](https://vb-audio.com/Cable/) instead; select the cable's other end in Discord. The microphone then opens only while an app records from the cable, and RustyMix has to be running.

## Hardware verification checklist

The Audio workflow runs the real program on Windows with virtual sound devices. It sets up the engine, measures the EQ, the delay and noise cancellation, removes the engine and compares the registry with before. These still need ears and hardware:

- Route two playing apps to different outputs. Move one across groups, mute, use the wheel, disconnect an output, reconnect and quit. Check the previous Windows preferences.
- Set up the output EQ, make a large cut and compare with bypass. Check for clicks, delay and changes after a pause, a reconnect and a restart of the PC. Remove it and check that the headset sounds as before.
- Set up the microphone. In a Discord call, listen for a quieter fan, a closed gate in silence and audible speech. Check device mute, that the test ends with the window, app restart and tray quit.
- Load a profile, save a modified copy and reopen offline. Check existing configurations and use a separate test config folder via RUSTYMIX_CONFIG_DIR if desired.
