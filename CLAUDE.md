# RustyMix

A free, lightweight audio mixer for Windows, made to replace SteelSeries Sonar. One `rustymix.exe`, written in Rust with
GPUI (gpui-kit on the `rf-gpui` fork). Game, Chat, Media and Aux each have a volume and an output, each output has its own EQ,
and the microphone gets noise cancellation.

The window is small and opens over the tray icon. How it works is in [docs/compact-window.md](docs/compact-window.md).

## Where things are

| Path | What |
| --- | --- |
| `src/window.rs`, `src/window/` | The window: mixer, apps and settings in `window.rs`; equalizer, microphone and profiles in `studio_ui.rs`; shared controls in `parts.rs` |
| `src/look.rs`, `src/glass.rs` | Colours, accent, font; HyperGlass behind the window |
| `src/main.rs`, `src/corner.rs`, `src/tray.rs`, `src/platform.rs` | Start, opening and closing the window, where it goes on the screen, tray icon, what only Windows has |
| `src/link.rs`, `src/link/pipe.rs` | The pipe through which rustydeck shows and changes the mixer. The questions and answers are written at the top of `link.rs`; rustydeck's side is its `src/mixer.rs`, so a change needs both |
| `src/model.rs`, `src/shared.rs` | Settings (`Config`), and the state shared between the window and the audio thread |
| `src/audio.rs`, `src/audio/policy.rs`, `src/hold.rs` | Volumes, which output each app plays on, and apps that set their own volume |
| `src/games.rs`, `src/programs.rs`, `src/icon.rs` | A game's own profile and when it plays; which program is in front, real names and icons |
| `src/profiles.rs`, `src/paste.rs` | Ready-made EQs and downloads; an EQ out of copied text |
| `src/headset.rs`, `src/arctis.rs` | The ChatMix wheel of SteelSeries headsets |
| `src/studio.rs`, `src/setup.rs` | EQ and microphone settings, and putting the engine on a device |
| `engine/`, `sound/` | The part that runs inside Windows' own audio process, and the sound processing |
| `.github/audio-e2e/` | Tests that play and record real sound on Windows |
| `docs/pictures/` | The pictures in the README, taken on Linux at double size (`GPUI_X11_SCALE_FACTOR=2`) with the made-up apps |
| `docs/channel-strips.md`, `docs/releasing.md` | How the EQ and the microphone work and their limits; how to release |

## Rules

- Never run `cargo fmt`. The code has long lines on purpose and a format would rewrite every file.
- The window never talks to Windows' audio. It changes `Config` through `MixerWindow::change`; the audio thread does the rest.
- Settings files from older versions must keep loading. New `Config` fields need a default.
- `place::VERSION` in `sound/src/place.rs` goes up only when `engine/` or `sound/` changes what the installed engine does.
  Raising it makes everyone allow the setup again.
- Quit gives every app its own volume and output back (`give_back` and `shutdown` in `main.rs`). Every new way to end the
  program has to go through it.
- While a game's profile plays, `studio.headset.eq` holds that, and `Config::playing` the user's own. Choose another output with
  `Config::choose_output` and stop with `State::stop`, or the user's own EQ gets lost.
- An app silently losing its sound is the worst bug this program can have, because the engine runs inside Windows' audio.
- Do not switch off or loosen a test to make it pass.
- Text in the window is short and plain. Keep the credits in the README.

## Decisions the owner has made

- "Output" and "Input" are the names, not "Headset" and "Microphone EQ". Output is turquoise.
- Game, Chat, Media and Aux have no EQ of their own.
- Every output keeps its own EQ.
- Profiles for games are a list of their own in Profiles. The Mixer shows apps with their icon and name.
- The theme choice is a simple row, not cards. The switches of a page stand in one column, just after its longest text.
- The tabs are Mixer, Equalizer, Profiles, Microphone, Apps, Settings. The headset is in Settings.
- Few sliders. The other numbers are boxes: a click never changes the value, a sideways drag moves on from the value it has.
- Closing the window always leaves RustyMix by the clock. Only Quit ends it.
- Apps can be dragged from one group to another.
- The logo is three thin faders, one with the colour. By the clock it has no tile and follows a light or dark taskbar. `docs/icon.py`
  draws all of it.
- For a new look the owner wants to see mockups and choose before anything is built.

## Checking a change

On Linux (needs `mingw-w64 libasound2-dev xvfb xdotool imagemagick mesa-vulkan-drivers` and `rustup target add x86_64-pc-windows-gnu`):

```bash
cargo test --workspace
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu
(cd .github/audio-e2e && cargo check --locked --target x86_64-pc-windows-gnu)
```

The window runs on Linux with made-up apps and devices, which is enough to look at the layout:

```bash
cargo build
Xvfb :7 -screen 0 560x540x24 &
DISPLAY=:7 RUSTYMIX_CONFIG_DIR=$(mktemp -d) RUSTYMIX_DEMO_ENGINE=1 ./target/debug/rustymix &
sleep 5; DISPLAY=:7 import -window root window.png
```

`RUSTYMIX_DEMO_WHEEL=1` adds a headset with a ChatMix wheel, `RUSTYMIX_DEMO_GAME=1` a game with a profile in front, and
`RUSTYMIX_DEMO_SONAR=1` a running Sonar. Real sound, the tray icon and HyperGlass exist only on Windows.

GitHub's Windows PCs do the rest:

- `ci.yml`: tests, clippy, the x64 and Arm builds, and the window used with the mouse (`.github/audio-e2e/src/pane.rs`), with pictures
  of every page. It runs on pull requests and on `main`, and can be
  started by hand on a branch. The artifact `rustymix-x64` is a build the owner can try.
- `audio.yml`: sets the engine up and measures the sound. The tests click at fixed places in the window, see
  the top of `.github/audio-e2e/src/pane.rs`, so a new layout needs new places there.
- `routes.yml`: apps move to another output and back.
