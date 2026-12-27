# The small window over the tray icon

One window of 500 × 496, the same for every page. It replaced the 1120 × 720 one of 0.4.0. The look is meant to feel like
[rustyfiles](https://github.com/gelenmedya/rustyfiles): quiet, compact, thin lines, one accent colour. The colours of the groups only
mark a slider's fill or a dot.

## Opening and closing

- `src/tray.rs` tells `main.rs` about each press on the icon and where the icon is. `corner::Clicks` turns presses into opening or
  closing. A press takes the focus first, which already hides the window, so a press within 400 ms of that counts as one on an open
  window. The second half of a double click changes nothing.
- `corner::place` puts the window beside the icon, inside the part of the screen without the taskbar. It knows taskbars on every
  side, ones that hide, icons in the `^` panel, scaling and a second screen. On a small screen the window is lower and its pages scroll.
- The window is a pop-up: above other windows, without a taskbar button. Its title is still `rustymix`, because the tests find it by that.
- It hides on Escape and when something else gets the focus, except while the engine is being set up: Windows' administrator question
  takes the focus then, and the window has to show how it went.
- Closing always leaves the program by the clock. Only Quit (in Settings, or in the icon's menu) ends it, through `shutdown` in `main.rs`.
  Without an icon, closing the window ends the program as well, because nothing could bring it back.

## HyperGlass

- `src/glass.rs` holds rustyfiles' glass engine, the crate `rf-glass`. It is compiled into `rustymix.exe`. There is no separate program or
  file that could be missing.
- The window is plain while the engine starts, turns see-through once it draws, and stays plain where it cannot. Settings then greys out
  the switch, says why and offers **Try again**.
- Frost, tint, refraction, saturation and surface come from rustyfiles' `settings.toml` when rustyfiles is there.
- `look::wash` is how much of the window's own colour lies over the glass: as little as in rustyfiles, following its "surface"
  setting. It gets stronger only over a bright picture (in the light theme a dark one), so that text stays readable. The engine says
  how bright the picture is. With a fixed strength that suits any picture, the glass could not be told from a plain window.
- On some versions of Windows the glass hides the window from screenshots and screen sharing (`CaptureMode::Affinity` in `rf-glass`).

## Menus, boxes, keyboard

- Menus and device lists are drawn inside the window, so they flip to the other side where they would not fit.
- Everything can be reached with Tab. The arrow keys move a slider or a number box, and pick in a menu.
- Animations follow Windows' own setting for them.
