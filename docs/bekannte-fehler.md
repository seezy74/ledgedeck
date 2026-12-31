# Bekannte Fehler

*[English](known-issues.md) · Deutsch*

Beide Fehler liegen in Hyprland und betreffen jede Touch-Oberfläche auf einem zweiten Monitor, nicht nur LedgeDeck. Gemeldet sind sie dort noch nicht. Die [englische Fassung](known-issues.md) ist so geschrieben, dass sie als Fehlerbericht taugt.

Beide waren am Gerät mit Hyprland 0.57.2 (Commit `11cbc6c5`) zu sehen, und die Ursachen sind im Quelltext dieser Fassung nachgelesen. Mit einem eigenen Testprogramm nachgestellt sind sie nicht. Ob der aktuelle Stand von Hyprland (git) sie noch hat, ist nicht geprüft.

Zwei Wörter kommen unten öfter vor. Eine **Ebene** ist eine Fläche, die nicht zu den normalen Fenstern gehört, sondern fest darüber oder darunter liegt, wie eine Leiste am Bildschirmrand oder das Deck. Ein **Grab** heißt, dass ein Programm vorübergehend alle Eingaben für sich beansprucht, wie ein aufgeklapptes Menü, das beim ersten Klick daneben zugeht.

## So lassen sie sich nachstellen

Noch nicht ausprobiert: Hier stehen nur Programme, mit denen es genauso gehen müsste wie mit dem Deck und einem Spiel.

- **Monitore:** zwei, einer davon mit Touchscreen, und die Standardkonfiguration von Hyprland mit diesen Zeilen. `DP-2` ist der mit dem Touchscreen:

  ```lua
  hl.monitor({ output = "DP-1", mode = "preferred", position = "0x0", scale = 1 })
  hl.monitor({ output = "DP-2", mode = "preferred", position = "auto", scale = 1 })
  -- In den Teil input = { … }, den es schon gibt:
  touchdevice = { output = "DP-2" },
  ```
- **Eine Ebene, die Berührungen annimmt:** zum Beispiel Waybar mit `"output": "DP-2"` und einem Modul mit `on-click`.
- **Ein Programm, das die Maus festhält oder einschließt:** zum Beispiel `weston-constraints` aus Weston. Jeder Klick darauf wechselt zwischen frei, eingeschlossen und festgehalten.

Zu einem Bericht gehört auch die Ausgabe von `hyprctl systeminfo`.

## Tipps gehen verloren, solange ein Programm die Maus festhält

**Fassung:** Hyprland 0.57.2 (Commit `11cbc6c5`), `input:follow_mouse = 1`

**So tritt es auf**

1. Zwei Monitore anschließen, einer davon mit einem Touchscreen, der ihm zugeordnet ist. Auf dem Touchscreen liegt eine Ebene, die Berührungen annimmt.
2. Auf dem anderen Monitor ein Spiel öffnen, das die Maus festhält, solange die rechte Maustaste gedrückt ist, um die Kamera zu drehen.
3. Die rechte Maustaste halten und auf die Ebene tippen.

**Erwartet:** Die Ebene bekommt die Berührung (`wl_touch.down`). Sie liegt auf einem anderen Monitor und hat mit der Maus nichts zu tun.

**Tatsächlich:** Der Tipp geht verloren. Nach dem Loslassen kommen Tipps wieder an.

**Ursache:** [`CInputManager::onTouchDown`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L17) sucht das berührte Element über [`refocus(TOUCH_COORDS)`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L62) und damit über `mouseMoveUnified()`. Diese Funktion kehrt zurück, bevor sie nach Ebenen oder Fenstern sucht, wenn [ein Programm die Maus festhält](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/InputManager.cpp#L318):

```cpp
if (!pointerOnly && m_pointerConstraints.apply(time, mouseCoords))
    return;
```

`onTouchDown` findet deshalb kein Ziel und [verwirft die Berührung](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L150) („oops, nothing found“).

**Betrifft:** jedes Programm, das den Mauszeiger sperrt oder einschließt, und jede Touch-Oberfläche auf einem anderen Monitor.

**Mögliche Lösung:** das Element unter dem Finger ohne diese Sperren suchen, denn sie gelten nur für die Maus.

## Tipps landen in einem anderen Fenster, solange ein Noctalia-Fenster offen ist

**Fassung:** Hyprland 0.57.2 (Commit `11cbc6c5`), `input:follow_mouse = 1`, gesehen mit Noctalia 5.8.0

**So tritt es auf**

1. Zwei Monitore anschließen, einer davon mit einem Touchscreen, der ihm zugeordnet ist. Auf dem Touchscreen liegt eine Ebene, die Berührungen annimmt.
2. Auf dem anderen Monitor die Maus über einem Fenster stehen lassen, zum Beispiel einem Browser.
3. Etwas öffnen, das `hyprland_focus_grab_v1` nutzt, zum Beispiel das Kontrollzentrum von Noctalia.
4. Auf die Ebene tippen.

**Erwartet:** Der Grab endet, und den Tipp bekommt die Ebene oder niemand.

**Tatsächlich:** Der Grab endet, und den Tipp bekommt das Fenster unter der Maus, obwohl es auf einem anderen Monitor liegt. Im Browser springt die Auswahl auf den ersten Tab, in Discord auf einen anderen Server. Die Ebene erfährt nichts davon.

**Ursache:** [`CInputManager::onTouchDown`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L17) ruft [`refocus(TOUCH_COORDS)`](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/Touch.cpp#L62) auf. In `mouseMoveUnified()` gehört das berührte Element nicht zum Grab, also [endet dieser](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/input/InputManager.cpp#L562-L565), und die Funktion kehrt zurück, weil `setGrab` den Fokus setzen soll. `CSeatManager::setGrab(nullptr)` ruft bei `follow_mouse = 1` aber [`refocus()` ohne die Position der Berührung](https://github.com/hyprwm/Hyprland/blob/v0.57.2/src/managers/SeatManager.cpp#L818) auf. Gesucht wird also an der Position der Maus, und `onTouchDown` schickt die Berührung an das Fenster, das dort gefunden wurde.

**Betrifft:** jede Berührung außerhalb eines Fensters mit Grab, sofern Maus und Finger an verschiedenen Stellen sind.

**Mögliche Lösung:** die Position der Berührung an das `refocus()` in `setGrab` weitergeben oder das berührte Element nach dem Ende des Grabs noch einmal suchen.

## Möglicher Umweg, bewusst nicht umgesetzt

LedgeDeck könnte den Touchscreen selbst lesen (`/dev/input`, mit `EVIOCGRAB`), dann wäre Hyprland an keiner Berührung mehr beteiligt. Dagegen spricht der Aufwand für einen seltenen Fall:

- Es braucht eine udev-Regel, die dem Benutzer Zugriff auf das Gerät gibt.
- Der Sperrbildschirm schützt das Deck dann nicht mehr von selbst. Das Deck müsste die Sperre abfragen und Tipps im Zweifel ignorieren.
- Beim Ausblenden, bei ausgeschaltetem Bildschirm und beim Abstecken müsste es das Gerät wieder freigeben.

Besser wäre eine Korrektur in Hyprland.
