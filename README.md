# LedgeDeck

*English · [Deutsch](README.de.md)*

![LedgeDeck, a touch deck for the Corsair Xeneon Edge on Linux](docs/images/title.webp)

A touch deck for the Corsair Xeneon Edge on Linux: Discord mic, media, apps and Home Assistant.
The Edge is a wide, flat touch monitor. The deck is made for Hyprland, and always one tap away.

![The deck: Discord, media and volume on the left, keys in the middle, Home Assistant on the right](docs/images/en/deck.png)

- **Discord:** mute your microphone and turn off your sound. The tiles show what Discord has confirmed, never a guess.
- **Keys** for programs, workspaces and commands, on as many pages as you like
- **Media and volume** of whatever is playing
- **Home Assistant:** lights, climate devices and sensors, in the order you choose
- **It leaves your game alone:** a tap does not take the keyboard focus or move the mouse.
- **A settings window** for everything, and a text file for those who prefer one
- **English and German**, depending on the language of your system

LedgeDeck is a hobby project. Not affiliated with or endorsed by Corsair. The same goes for Discord and
Home Assistant.

## What you need

LedgeDeck is made for one particular setup and does not run without it:

- **A Corsair Xeneon Edge**, also connected with USB. Touch comes over USB, so a cable for the picture alone
  is not enough. The deck finds the Edge by its name and never appears on another monitor.
- **Hyprland** with its Lua configuration. Tested with 0.57.2.
- **uwsm** and systemd. [uwsm](https://github.com/Vladimir-csp/uwsm) starts Hyprland as a session of systemd,
  which every Arch Linux has. The deck starts with that session, and it starts programs through uwsm.
- **Arch Linux or a distribution based on it.** Others need packages as recent as these: Rust 1.95, GTK 4.22,
  libadwaita 1.9, gtk4-layer-shell 1.3.

So far, LedgeDeck has run on one computer, with a distribution based on Arch. Nobody has tried a freshly
installed system or another distribution yet.

On Arch Linux, this installs everything that is needed to build and run it:

```
sudo pacman -S --needed git base-devel rust hyprland uwsm gtk4-layer-shell libadwaita libpulse
```

If you already have `rustup`, leave out `rust`: the two packages exclude each other.

Optional:

- **Discord**, the regular program. Discord in the browser cannot be controlled. Discord as a Flatpak has not
  been tried, and the deck probably does not find it.
- **Home Assistant**, reachable from your computer
- **A keyring**, if you use Discord or Home Assistant: their logins are stored there and nowhere else. Hyprland
  does not bring one. `sudo pacman -S gnome-keyring libsecret` installs one, and it has to be unlocked when you
  log in. GDM and SDDM usually do that, and the
  [ArchWiki](https://wiki.archlinux.org/title/GNOME/Keyring#Using_the_keyring) explains the other cases.
- **Noctalia 5.** The deck takes over the colors that Noctalia writes for GTK programs, and the settings offer
  ready-made keys, for example for screenshots.

## Before you start

- **Start Hyprland through uwsm.** On the login screen, choose “Hyprland (uwsm-managed)”. If you log in without a
  login screen, the [Hyprland wiki](https://wiki.hypr.land/useful-utilities/uwsm/) shows what to add. Then check it:

  ```
  systemctl --user is-active graphical-session.target
  ```

  This has to say `active`. Otherwise the deck can be installed, but it never starts.
- **Set up the monitor.** The deck is made for 1920×540, which is what you get with a scale of 1.33. Other scales
  have not been tried. `hyprctl monitors` shows what the Edge is called, for example `DP-2`. Put that name into your
  `~/.config/hypr/hyprland.lua`, twice:

  ```lua
  hl.monitor({
      output   = "DP-2",
      mode     = "2560x720@60.27",
      position = "auto",
      scale    = 1.333333,
  })

  hl.config({
      input = {
          touchdevice = { output = "DP-2" },
      },
  })
  ```

  The second part tells Hyprland that the touchscreen belongs to the same monitor. If your file already has a part
  `input = {`, add the line with `touchdevice` there.
- **Make `ledgedeck` available in the terminal.** The program is installed to `~/.local/bin`, which not every shell
  searches. The line for your shell fixes that, in a new terminal:

  ```
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc    # bash
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc     # zsh
  fish_add_path ~/.local/bin                                  # fish
  ```

## Install and update

Run this as your normal user, without `sudo`:

```
git clone https://github.com/seezy74/ledgedeck.git
cd ledgedeck
./install.sh
```

This builds the program, which takes a few minutes the first time, sets it up as a service of your user
and starts the deck. From then on it is there every time you log in.

To update, run `git pull` and `./install.sh` in the same folder. Your configuration and logins stay as they are. If
the settings window is open while you update, close it and open it again.

## First steps

Open **LedgeDeck Settings** in your launcher, or run `~/.local/bin/ledgedeck settings` in a terminal. Every change
is on the deck right away, there is no button for saving. Ctrl+Z undoes it.

![The settings window with the section “Keys”](docs/images/en/settings-keys.png)

- **Keys:** + adds a key, for example for an installed program. Drag keys to reorder them, also onto another
  page. On the right you change the name, the icon and what the key does. A key whose program is not
  installed has a warning sign.
- **Home Assistant:** choose devices on the right, reorder and rename them on the left.
- **Connections:** connect Discord and Home Assistant, see whether they work, read the log and restart
  the deck.

On the deck itself:

- Swipe in the middle to change the page. Swipe on a light to dim it.
- The key “Hide deck” makes room for the windows below it. An arrow at the bottom edge brings the deck
  back.
- `ledgedeck toggle` does the same. For a keyboard shortcut, add something like this to your Hyprland
  configuration:

  ```lua
  hl.bind(mainMod .. " + F12", hl.dsp.exec_cmd("~/.local/bin/ledgedeck toggle"))
  ```

## Connect Discord

In the settings, open “Connections” and click “Set up” next to Discord. The window guides you through it
and gives you everything you have to copy. It takes about two minutes:

1. You create a small application of your own in Discord's
   [developer portal](https://discord.com/developers/applications). This is free.
2. You enter the redirect `http://127.0.0.1` there and turn on “Public Client”.
3. You copy the “Application ID” into the settings.
4. Discord asks whether your application may have access, and you agree.

**Why your own application?** As long as Discord has not approved an application, only the people on its
[list of testers](https://docs.discord.com/developers/topics/rpc) can use it to control Discord, and there is room for
50 of them. One application for everybody would therefore not work, but your own works for you. This also means
that LedgeDeck depends on Discord keeping this door open.

**You need no secret.** The portal also shows a “Client Secret”. LedgeDeck does not need it, so do not enter
it anywhere.

In the terminal, `ledgedeck setup discord` does the same.

## Connect Home Assistant

In the settings, open “Connections” and click “Set up” next to Home Assistant. You need two things:

- the address, which is the first part of what your browser shows, for example `http://192.168.1.20:8123`
- a “long-lived access token”, which you create in your Home Assistant profile under “Security”

It is best to log in to Home Assistant as a separate user without administrator rights and to create the token
there. With `http://`, everything travels through your home network unencrypted, including the token.

LedgeDeck only ever sends the token to the address you entered it for. If the address changes, even just from
`https://` to `http://`, you sign in again.

Then choose your devices under “Home Assistant”. What is below the line is what you see on the deck only
after swiping.

![The settings window with the section “Home Assistant”](docs/images/en/settings-home-assistant.png)

In the terminal, `ledgedeck setup home-assistant` does the same, and `ledgedeck ha list` shows all devices
with their IDs.

## The configuration file

Everything except the logins is in `~/.config/ledgedeck/config.toml`. You can edit the file yourself, even
while the settings window is open. Your comments stay, and changes take effect as soon as you save.

```toml
[[page]]                       # a page, up to 18 keys
name = "Games"

[[page.key]]                   # a key on this page
label = "Steam"
icon = "steam"                 # name of an icon, path (PNG, SVG) or one or two characters
action = { type = "launch", command = ["steam"] }
# hold = true                  # has to be held instead of tapped

[home]
url = "http://192.168.1.20:8123"
entities = [                   # in this order on the deck
  "climate.living_room",
  "light.ceiling",
  "sensor.humidity",
]

[home.names]                   # your own names on the deck
"sensor.humidity" = "Bathroom"
```

- All kinds of actions are explained at the top of the file. Never put passwords into it.
- If something is wrong, the last valid version stays active, and the deck shows the line and the reason. If
  the file is already wrong when the deck starts, Discord and Home Assistant stay off until you correct it.
- Each time you open the settings window, it saves the file as `config.toml.bak` before its first change. This
  replaces the backup from the time before.
- A program that the service does not find, for example in `~/.local/bin`, needs the full path:
  `command = ["/home/you/.local/bin/program"]`, without `~`.

## How the microphone is protected

The worst mistake the deck could make is to say “Muted” while others can hear you. That is why it works like
this:

- **It only shows what Discord has confirmed.** If there is no answer to a tap within 2 seconds, the tile says
  “Not confirmed”.
- **It asks Discord again every 5 seconds.** If Discord hangs, an old “Muted” can stay for up to 7 seconds,
  then the tile turns gray. If the deck itself hangs, it can take about half a minute until it ends and starts
  again.
- **It never turns your microphone on by itself.** But it does mute it: if the microphone was muted when the
  deck last saw it, the deck mutes it again after every new connection, even if you have turned it on in Discord
  in the meantime. If it turns on within the first 5 seconds after that, the deck mutes it once more. The
  second time it stays on.
- **A tap does not open the microphone by accident.** If your microphone was muted just before your tap, the tap
  does not open it again. Muting has no such delay: as soon as the tile says “On”, a tap mutes.

The tiles switch Discord only. Other programs can still use your microphone.

## Known issues

Both are in Hyprland, not in the deck. The details are in [docs/known-issues.md](docs/known-issues.md).

- **Taps do nothing while a game holds the mouse**, for example while you hold the right mouse button to turn
  the camera. After you let go, they work again.
- **With a Noctalia window open, a tap hits another program.** If the control center is open, the next tap on the
  deck only closes it, and it also arrives as a click in the window under the mouse. It is better to close
  the control center with the mouse or the keyboard.

Also good to know:

- Discord allows about two new connections per minute. After several restarts in a row, “Connecting…”
  therefore takes longer.
- The deck shows album covers only from local PNG and JPEG files. Otherwise there is a music symbol.
- Windows on a workspace of the Edge are below the deck. Hide the deck to use them.

## Privacy

There is no telemetry and no search for updates. LedgeDeck connects to:

- the Discord program on your computer, and `discord.com` to sign in and renew the login
- your Home Assistant, at the address you have entered

Both only after you have set them up. Building the program also downloads its libraries from crates.io.

| What | Where |
|---|---|
| Keys, pages, chosen devices, Application ID, address of Home Assistant | `~/.config/ledgedeck/` |
| Whether your microphone and sound were off | `~/.local/state/ledgedeck/` |
| Logins for Discord and Home Assistant | only in your keyring |
| Messages, including the error output of commands that fail | the log of systemd |

## If something does not work

Gray means that the deck does not know the state right now, and a tap does nothing.

| On the deck | What it means |
|---|---|
| “Connecting…” | With Discord, this can take half a minute. |
| “Not connected” | Discord is not running or does not respond. The deck keeps trying by itself. |
| “Home Assistant unavailable” | Home Assistant is not running or cannot be reached. Check its address in the settings under “Connections”, and your network. The deck keeps trying by itself. |
| “Sign in” | There is no login yet, it is no longer valid, or the address of Home Assistant has changed. Open the settings, “Connections”. |
| “Unavailable” on a tile | Home Assistant cannot reach this one device. |
| “Failed” on a key | The program or command could not be started or ended with an error. The reason is in the log. |
| “Xeneon Edge not connected” in the log | Hyprland does not see the monitor. Check with `hyprctl monitors`. |

In the settings under “Connections”, you find the status of both connections, the log and a button to
restart the deck. In the terminal:

```
journalctl --user -u ledgedeck -n 50
systemctl --user restart ledgedeck
```

If the deck crashes several times, the service waits longer before each restart, up to 30 seconds.

## Uninstall

```
./install.sh --remove
```

Your configuration and logins stay. The script shows how to delete them as well, and where to end the access in
Discord and Home Assistant.

## Contribute and translate

Bug reports are welcome. Please add the version (`ledgedeck --version`), the version of Hyprland and the lines
from the log, and check them for private information first.

Nearly all texts are in two files. [i18n/README.md](i18n/README.md) explains how to improve them, where the others
are and how to add a language. To check a change to the program:

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The tests need `dbus-daemon`, `dbus-run-session` and `bwrap`, which are in the packages `dbus` and `bubblewrap` on
Arch Linux. In a container, some of them may fail.

`cargo test --test audio -- --ignored` also checks the volume against a separate PipeWire in a temporary
folder. It needs `pipewire`, `pactl` and `pw-metadata`.

## License

LedgeDeck is available under the [MIT license](LICENSE).

Most icons in the pictures on this page are from the
[Adwaita icon theme](https://gitlab.gnome.org/GNOME/adwaita-icon-theme) of the GNOME project (CC BY-SA 3.0). They are
not part of LedgeDeck, which shows the icons of the theme you use.

The title picture is an illustration. The logos of Linux, Hyprland and Rust in it belong to their owners, who have
nothing to do with LedgeDeck.
