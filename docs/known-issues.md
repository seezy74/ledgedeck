# Known issues

*English · [Deutsch](bekannte-fehler.md)*

Both issues are in Hyprland and affect every touch surface on a second monitor, not only LedgeDeck. Each section
stands on its own, so that it can be used as a bug report. They have not been reported yet.

Both were seen on a real device with Hyprland 0.57.2 (commit `11cbc6c5`), and the causes were found by reading the
source code of that version. They have not been reproduced with a separate test program. Whether the current git version
of Hyprland still has them was not checked.

## How to reproduce them

Not tried yet: this only names programs that should show the same as the deck and a game.

- **Monitors:** two of them, one with a touchscreen, and the default configuration of Hyprland with these lines, where
  `DP-2` is the one with the touchscreen:

  ```lua
  hl.monitor({ output = "DP-1", mode = "preferred", position = "0x0", scale = 1 })
  hl.monitor({ output = "DP-2", mode = "preferred", position = "auto", scale = 1 })
  -- In the part input = { … } that is already there:
  touchdevice = { output = "DP-2" },
  ```
- **A layer surface that takes touch input:** for example Waybar with `"output": "DP-2"` and a module with `on-click`.
- **A client that locks or confines the pointer:** for example `weston-constraints` from Weston. Every click on it
  switches between free, confined and locked.

The output of `hyprctl systeminfo` belongs to a report as well.

## Touch input is lost while a client locks or confines the pointer

**Version:** Hyprland 0.57.2 (commit `11cbc6c5`), `input:follow_mouse = 1`

**Steps to reproduce**

1. Connect two monitors, one of them with a touchscreen that is mapped to it. Show a layer surface that takes touch
   input on the touchscreen.
2. On the other monitor, open a game that locks the pointer while the right mouse button is held, to turn the
   camera.
3. Hold the right mouse button and tap the layer surface.

**Expected:** The layer surface gets `wl_touch.down`. It is on another monitor and has nothing to do with the pointer.

**Actual:** The tap is dropped. After the button is released, taps arrive again.

**Cause:** [`CInputManager::onTouchDown`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L17) looks for the touched surface by calling
[`refocus(TOUCH_COORDS)`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L62), which
calls `mouseMoveUnified()`. That function returns before it looks for any surface if
[a pointer constraint applies](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/InputManager.cpp#L318):

```cpp
if (!pointerOnly && m_pointerConstraints.apply(time, mouseCoords))
    return;
```

So `onTouchDown` finds nothing and
[gives up](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L150) (“oops, nothing found”).

**Affects:** every client that locks or confines the pointer, together with every touch surface on another monitor.

**Possible fix:** find the surface under the finger without the pointer constraints, as they are about the pointer
only.

## A touch that ends a focus grab goes to the window under the mouse

**Version:** Hyprland 0.57.2 (commit `11cbc6c5`), `input:follow_mouse = 1`, seen with Noctalia 5.8.0

**Steps to reproduce**

1. Connect two monitors, one of them with a touchscreen that is mapped to it. Show a layer surface that takes touch
   input on the touchscreen.
2. On the other monitor, leave the mouse above a window, for example a browser.
3. Open something that uses `hyprland_focus_grab_v1`, for example the control center of Noctalia.
4. Tap the layer surface.

**Expected:** The grab ends, and the tap goes to the layer surface or to nobody.

**Actual:** The grab ends, and the window under the mouse gets the tap, although it is on another monitor. In a
browser, the first tab is selected. In Discord, another server is opened. The layer surface gets nothing.

**Cause:** [`CInputManager::onTouchDown`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L17)
calls [`refocus(TOUCH_COORDS)`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L62). In `mouseMoveUnified()`, the touched surface is not part of the
grab, so
[the grab is ended](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/InputManager.cpp#L562-L565) and
the function returns, because `setGrab` is supposed to set the focus. But with `follow_mouse = 1`,
`CSeatManager::setGrab(nullptr)` calls
[`refocus()` without the position of the touch](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/SeatManager.cpp#L818).
The search therefore starts again at the position of the mouse, and `onTouchDown` sends `wl_touch.down` to the window
that was found there.

**Affects:** every touch outside a surface with a grab, if the mouse and the finger are in different places.

**Possible fix:** pass the position of the touch on to the `refocus()` in `setGrab`, or look for the touched surface
once more after the grab has ended.

## A possible workaround, and why LedgeDeck does not use it

LedgeDeck could read the touchscreen itself (`/dev/input` with `EVIOCGRAB`). Hyprland would then have no part in any
touch. That is a lot for a rare case:

- It needs a udev rule that gives the user access to the device.
- The lock screen would no longer protect the deck by itself. The deck would have to ask whether the screen is locked,
  and ignore taps if in doubt.
- It would have to release the device when it is hidden, when the screen is off and when the monitor is unplugged.

A fix in Hyprland is the better way.
