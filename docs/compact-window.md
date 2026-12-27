# Brief: a small window over the tray icon

Status: planned, nothing built yet. Written after 0.4.0.

## What the owner asked for

1. The window becomes a lot smaller.
2. A click on the tray icon opens it just above the tray.
3. It feels modern, like [rustyfiles](https://github.com/gelenmedya/rustyfiles).
4. The HyperGlass option comes back.

The small window replaces the 1120 × 720 one; it is not a second window beside it. Everything the app does today has to stay
reachable: mixer, equalizer, profiles, microphone, apps, headset, settings.

## Order of work

1. **Mockups first.** Three directions for the mixer in the small window, dark and light, on glass and solid. The owner picks one.
2. **All the other pages** in the chosen direction. The equalizer and the microphone are the hard ones: ten bands, a graph and
   device lists have to fit.
3. **Build it**, then give the owner a Windows build to try. Glass and the place over the tray can only be judged on a real PC.

## The window

Opened now by `open_mixer` in `src/main.rs`, from `tray.rs` (a click), from a second start of the program
(`platform::single_instance`), and at the first start.

- `WindowKind::PopUp` gives a window that stays on top and has no taskbar button. Keep the title `rustymix`: the tests find the
  window by it. The title bar and its buttons go.
- `TrayIconEvent::Click` carries `rect`, the icon's place in physical pixels; today `tray.rs` drops it. When nobody clicked
  (a second start), `TrayIcon::rect()` gives the same.
- Centre the window on the icon, then keep it inside the monitor's work area with a small margin, so it never covers the
  taskbar. Put that calculation in a function of its own with tests: scaling of 100, 125 and 150 %, a second monitor, a taskbar
  at the top or a side, and an icon that sits in the `^` overflow, whose `rect` is not on the taskbar.
- The window hides when the user clicks elsewhere (`observe_window_activation`) or presses Escape. Hide it as now
  (`platform::set_window_visible`), so that it opens at once the next time.
- A click on the icon while the window is open has to close it. The click takes the focus first, which already hides the window,
  so without care the same click opens it again. A double click also sends two events.
- Windows' administrator question takes the focus during **Set up** and **Remove**. The window must come back, or stay, and show
  how it went.
- The device lists and menus are drawn inside the window, so they have to fit in it.
- `close_to_tray` and `start_hidden` lose part of their meaning. Decide with the owner what is left of them. Quit stays in the
  icon's menu.

## The look

rustyfiles is public and MIT licensed, so its code can be read and reused with credit. Worth looking at (commit `53049ff`):

- `docs/readme/projects-dark.png` and `projects-light.png`: the look on glass.
- `crates/rf-app/whats_new/pictures/1.3.4-emoji-panel.webp`: its own small pop-up, the closest thing to this window. Text tabs
  with a short accent line under the chosen one, thin line icons, rows that light up under the pointer, little decoration.
- `crates/rf-app/src/emoji_panel/`: how that pop-up is opened and placed.
- `crates/rf-app/src/theme.rs`: the colours. `crates/rf-ui/src/tokens.rs`: corners of 6, 8 and 12 px, and the spacing.

In short: quiet and neutral, almost no filled colour, thin 1 px borders, one accent, small text, tight rows. That is close to the
opposite of today's look with its large coloured cards and big numbers. The group colours still help to tell the groups apart,
but as a small mark or a slider's fill, not as a whole card. The accent already follows rustyfiles or Windows (`look.rs`).

## HyperGlass

It was removed in `b24ca45`, before 0.4.0. That commit shows every place it touched, and the code before it still works as a base:

```bash
git show b24ca45^:src/glass.rs
git show b24ca45
```

- The engine is the crate `rf-glass` from the rustyfiles repository (Windows only). RustyMix used commit `c9cc4c8`; the engine has
  changed since, so look at a newer one. It has `set_opening`, which prevents a dark flash when a window opens with glass.
- Do not revert the commit. `look.rs` and the palette were rewritten after it.
- Bring back: the crate, `src/glass.rs`, `hyperglass_enabled` in `Config` (it was on by default), the frost, tint, refraction,
  saturation and surface values read from rustyfiles' `settings.toml`, the clear palette over glass, and the switch in Settings.
- Glass can fail or be missing. The window then falls back to a plain background, and Settings says so.
- The window is now hidden and shown all the time: call `rf_glass::shown` after showing it.
- Text has to stay readable over any picture behind the glass, in light and dark.
- On some versions of Windows the glass hides the window from screenshots and screen sharing (`CaptureMode::Affinity` in
  `rf-glass`). The picture that CI takes may then not show it.

## What else changes with it

- `.github/audio-e2e/src/main.rs`: `click` sets the window to 1000 × 700 and clicks at fixed places. `ci.yml` waits for a
  window at start and takes its picture.
- `README.md` and `docs/screenshot.png` show the old window.
- `room()`, `NAVIGATION` and the column widths in `src/window.rs` assume a wide window.
- `engine/` and `sound/` do not change, so `place::VERSION` stays as it is.
