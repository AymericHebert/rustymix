# RustyMix Microphone for Windows 11 x64

This optional WaveRT driver provides a stereo 48 kHz PCM16 playback feed and a recording endpoint on one root-enumerated adapter. The application performs all signal processing. The driver contains no file recording, network service, custom IOCTL or additional user-mode process. Any app with access to the feed can mix into this microphone. Keep the feed dedicated to RustyMix.

The output of [build.ps1](build.ps1) is an **unsigned development package**. Normal Windows installations require a Microsoft-signed package. Do not install the unsigned files on your everyday PC. No production signing keys or private certificates are stored in this repository.

## Build

From a Visual Studio 2022 x64 Developer PowerShell (64-bit MSBuild) with Desktop development with C++, NuGet and the Windows driver build tools available, run `./driver/build.ps1`. The script restores the pinned Windows SDK/WDK packages and builds the x64 driver, INF and catalog under `driver/out`. It does not install the driver.

For the standalone transport test run `g++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined driver/tests/pipe.cpp -o pipe-test && ./pipe-test` on Linux.

## Origin and license

The driver project is adapted from Microsoft's [Simple Audio Sample](https://github.com/microsoft/Windows-driver-samples/tree/bc620750290b6bd463a8168ade5e54255ab9cac7/audio/simpleaudiosample). The driver directory is distributed under the [Microsoft Public License](LICENSE). The Rust application remains under its own license.

The adapter and single-pin WaveRT infrastructure are retained. RustyMix replaces the test generator and disk writer with a bounded nonpaged queue. The sample has one adapter and one stream per direction. Windows shared mode fans out the capture stream to multiple consumers. Losing either side discards queued audio. Underruns yield silence and overruns drop the oldest frames. The driver opts out of automatic default assignment.

## Signed package validation

1. Review the driver, run the applicable Windows Hardware Lab Kit tests and submit it through the [Microsoft hardware dashboard](https://learn.microsoft.com/windows-hardware/drivers/dashboard/). Use the returned Microsoft-signed files for deployment. The CI archive is build output only.
2. On a Windows 11 x64 test machine, open elevated PowerShell with the WDK available. Run the following from the repository root with paths to the signed directory and Microsoft tools.

   ```powershell
   .\driver\install-signed.ps1 -Package $signedDirectory -SignTool $signToolPath -DevCon $devConPath
   ```

   The script checks the tool signatures, catalog signer and catalog membership of the SYS and INF before invoking DevCon. Staging an INF alone does not create the required root device. Keep the adapter installed once. RustyMix runs without elevation and does not load the WDK.
3. Verify that the original playback, communications and recording defaults have not changed. Check the Sound control panel for the recording device **RustyMix Microphone** and playback device **RustyMix Mic Feed**. Windows may add a generic prefix such as “Microphone”.
4. With other recording apps closed, run `cargo test --locked virtual_mic_session_lifecycle -- --ignored` to check activation and release of the virtual capture session. Follow the [Discord setup](../docs/channel-strips.md#discord-input) and check first-use permission prompts, mic test, voice chat, audio with two capture clients, end-of-call silence, mute, sleep/resume and device removal. Check CPU and working set in the tray both with and without a listener. Test with Driver Verifier on a disposable test machine before release.
5. To remove, close clients, set **Send to** to **Off**, then uninstall the RustyMix adapter under **Sound, video and game controllers** in Device Manager. Check the Hardware Ids field for `ROOT\RustyMixMic` before uninstalling. Remove the driver package when prompted if it is no longer needed.
