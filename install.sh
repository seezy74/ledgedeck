#!/usr/bin/env bash
# Installs or updates LedgeDeck for the current user, or removes it. Never
# touches the configuration, the saved state or the keyring.
set -euo pipefail

readonly service=ledgedeck.service
# The settings window, for the desktop.
readonly window=io.github.seezy74.LedgeDeck.Settings
readonly repository=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
readonly config_home=${XDG_CONFIG_HOME:-$HOME/.config}
readonly state_home=${XDG_STATE_HOME:-$HOME/.local/state}
readonly data_home=${XDG_DATA_HOME:-$HOME/.local/share}
readonly bin_dir=$HOME/.local/bin
readonly unit_dir=$config_home/systemd/user
readonly entry=$data_home/applications/$window.desktop
readonly icon_theme=$data_home/icons/hicolor
readonly icon=$icon_theme/scalable/apps/$window.svg

# Everything that people read, in English and in German. %s is filled in, in the
# same order in both.
declare -rA texts=(
    [usage.en]='Usage:
  ./install.sh           builds LedgeDeck and sets it up; also for updating
  ./install.sh --remove  removes LedgeDeck; the configuration and logins stay'
    [usage.de]='Aufruf:
  ./install.sh              baut LedgeDeck und richtet es ein; auch zum Aktualisieren
  ./install.sh --entfernen  entfernt LedgeDeck, Konfiguration und Anmeldungen bleiben'

    [error.en]='Error: %s'
    [error.de]='Fehler: %s'
    [root.en]='Please run this without sudo. LedgeDeck belongs to your user.'
    [root.de]='Bitte ohne sudo starten. LedgeDeck gehört zu deinem Benutzer.'

    # What is missing, and its package if that is known.
    [missing-package.en]='%s is missing. Install it with: sudo pacman -S %s'
    [missing-package.de]='%s fehlt. Installiere es mit: sudo pacman -S %s'
    [missing-program.en]='%s is missing. Install it with the package manager of your distribution.'
    [missing-program.de]='%s fehlt. Installiere es mit der Paketverwaltung deiner Distribution.'
    [missing-library.en]='%s or newer is missing. Install it with the package manager of your distribution,
together with the files for developers if they are a package of their own.'
    [missing-library.de]='%s fehlt. Installiere es mit der Paketverwaltung deiner Distribution,
samt den Dateien für Entwickler, falls sie ein eigenes Paket sind.'

    [missing-any-library.en]='%s is missing. Install it with the package manager of your distribution,
together with the files for developers if they are a package of their own.'
    [missing-any-library.de]='%s fehlt. Installiere es mit der Paketverwaltung deiner Distribution,
samt den Dateien für Entwickler, falls sie ein eigenes Paket sind.'
    [old-rust.en]='Your Rust has version %s, but LedgeDeck needs %s or newer.
Update it like the rest of your system, or with “rustup update” if you use rustup.'
    [old-rust.de]='Dein Rust hat die Version %s, LedgeDeck braucht mindestens %s.
Aktualisiere es wie den Rest deines Systems, oder mit „rustup update“, falls du rustup benutzt.'

    [no-systemd.en]='Your systemd cannot be reached. Nothing was changed.
Run this script in a terminal of your normal login, not after su.'
    [no-systemd.de]='Dein systemd ist nicht erreichbar. Es wurde nichts verändert.
Rufe das Skript in einem Terminal deiner normalen Anmeldung auf, nicht nach su.'
    [building.en]='Building LedgeDeck. The first time this takes a few minutes.'
    [building.de]='LedgeDeck wird gebaut. Beim ersten Mal dauert das ein paar Minuten.'
    [build-failed.en]='The build failed. Nothing was changed.'
    [build-failed.de]='Der Bau ist fehlgeschlagen. Es wurde nichts verändert.'
    # What systemd calls the service.
    [service.en]='LedgeDeck, the touch deck on the Xeneon Edge'
    [service.de]='LedgeDeck, das Touch-Deck auf dem Xeneon Edge'
    [not-reloaded.en]='LedgeDeck is copied, but systemd has not reloaded its services.
Run ./install.sh again.'
    [not-reloaded.de]='LedgeDeck ist kopiert, aber systemd hat seine Dienste nicht neu eingelesen.
Rufe ./install.sh noch einmal auf.'
    [not-enabled.en]='LedgeDeck is copied, but will not start by itself when you log in: systemd refuses.
Run ./install.sh again.'
    [not-enabled.de]='LedgeDeck ist kopiert, startet aber beim Anmelden nicht von selbst: systemd lehnt das ab.
Rufe ./install.sh noch einmal auf.'
    [not-running.en]='LedgeDeck is installed but not running. Have you already started it by hand?
Then quit it and start the service with: systemctl --user restart ledgedeck
Otherwise the reason is here: journalctl --user -u ledgedeck -n 30'
    [not-running.de]='LedgeDeck ist installiert, läuft aber nicht. Hast du es schon von Hand gestartet?
Dann beende es und starte den Dienst mit: systemctl --user restart ledgedeck
Sonst steht der Grund hier: journalctl --user -u ledgedeck -n 30'
    [running.en]='Done. The deck is running, and from now on it starts every time you log in.'
    [running.de]='Fertig. Das Deck läuft und startet ab jetzt bei jedem Anmelden.'
    [starts-later.en]='Done. The deck starts the next time you log in, but only with “Hyprland (uwsm-managed)”.'
    [starts-later.de]='Fertig. Das Deck startet beim nächsten Anmelden, aber nur mit „Hyprland (uwsm-managed)“.'

    [icon-later.en]='Note: The icon may only appear after the next login.'
    [icon-later.de]='Hinweis: Das Symbol erscheint vielleicht erst nach dem nächsten Anmelden.'
    [no-icon.en]='Note: The icon for the launcher could not be created.'
    [no-icon.de]='Hinweis: Das Symbol für den App-Starter ließ sich nicht anlegen.'
    [no-entry.en]='Note: The entry in the launcher could not be created.'
    [no-entry.de]='Hinweis: Der Eintrag im App-Starter ließ sich nicht anlegen.'
    [settings.en]='To set it up, open “LedgeDeck Settings” in the launcher.'
    [settings.de]='Einrichten kannst du es im App-Starter unter „LedgeDeck-Einstellungen“.'
    [settings-command.en]='To set it up, run: "%s" settings'
    [settings-command.de]='Einrichten kannst du es mit: "%s" settings'
    [not-in-path.en]='
%s is not in your PATH, so the command “ledgedeck” will not be
found. In the fish shell, this fixes it once and for all: fish_add_path "%s"
In other shells:
  bash: echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.bashrc
  zsh:  echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.zshrc
Then open a new terminal.'
    [not-in-path.de]='
%s ist nicht in deinem PATH. Der Befehl „ledgedeck“ wird deshalb nicht
gefunden. In der fish-Shell behebt das einmalig: fish_add_path "%s"
In anderen Shells:
  bash: echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.bashrc
  zsh:  echo '\''export PATH="$HOME/.local/bin:$PATH"'\'' >> ~/.zshrc
Öffne danach ein neues Terminal.'

    [not-stopped.en]='The service could not be stopped. Nothing was removed.'
    [not-stopped.de]='Der Dienst lässt sich nicht beenden. Es wurde nichts entfernt.'
    [not-forgotten.en]='The service is removed, but systemd has not reloaded its services.
Run ./install.sh --remove again.'
    [not-forgotten.de]='Der Dienst ist entfernt, aber systemd hat seine Dienste nicht neu eingelesen.
Rufe ./install.sh --entfernen noch einmal auf.'
    # The directories of the configuration and of the state.
    [removed.en]='LedgeDeck is removed. Your configuration and logins are still there.
To delete them as well:
  rm -r "%s" "%s"
  secret-tool clear application ledgedeck kind discord
  secret-tool clear application ledgedeck kind home-assistant
You end the access itself in Discord under “User Settings”, “Authorized Apps”,
and in Home Assistant in your profile under “Security”.'
    [removed.de]='LedgeDeck ist entfernt. Deine Konfiguration und die Anmeldungen sind noch da.
So löschst du auch sie:
  rm -r "%s" "%s"
  secret-tool clear application ledgedeck kind discord
  secret-tool clear application ledgedeck kind home-assistant
Den Zugang selbst beendest du in Discord unter „Einstellungen“, „Autorisierte Apps“
und in Home Assistant in deinem Profil unter „Sicherheit“.'
)

# The same choice as in src/i18n.rs: German for German systems, otherwise English.
choose_language() {
    local locale=${LC_ALL:-${LC_MESSAGES:-${LANG:-C}}} code codes
    case ${locale%%.*} in
        C | POSIX) echo en && return ;;
    esac
    IFS=: read -ra codes <<<"${LANGUAGE:-$locale}"
    for code in "${codes[@]}"; do
        code=${code%%[_.@-]*}
        case ${code,,} in
            de | en) echo "${code,,}" && return ;;
        esac
    done
    echo en
}
language=$(choose_language)
readonly language

# say NAME VALUE...
say() {
    local format=${texts[$1.$language]}
    # shellcheck disable=SC2059
    printf "$format\n" "${@:2}"
}

fail() {
    say error "$(say "$@")" >&2
    exit 1
}

# missing program|library|any-library NAME PACKAGE. The package is the one on Arch Linux, others
# have other names. "pacman" would be a game elsewhere.
missing() {
    if command -v pacman-key >/dev/null; then
        fail missing-package "$2" "$3"
    else
        fail "missing-$1" "$2"
    fi
}

# Cargo.toml says which Rust is needed. If either version is unclear, cargo decides.
check_rust() {
    local found needed major minor
    [[ $(<"$repository/Cargo.toml") =~ $'\n'rust-version\ =\ \"(([0-9]+)\.([0-9]+)) ]] || return 0
    needed=${BASH_REMATCH[1]} major=${BASH_REMATCH[2]} minor=${BASH_REMATCH[3]}
    found=$(rustc --version 2>/dev/null) || return 0
    [[ $found =~ ^rustc\ (([0-9]+)\.([0-9]+)[^\ ]*) ]] || return 0
    if ((BASH_REMATCH[2] < major || (BASH_REMATCH[2] == major && BASH_REMATCH[3] < minor))); then
        fail old-rust "${BASH_REMATCH[1]}" "$needed"
    fi
}

# Puts its input in place in one step, so that nobody ever sees half of it. The
# running deck keeps the old file until it ends. In one chain, as "set -e" does
# not count where somebody asks whether it has worked.
place() {
    local target=$1 mode=$2
    mkdir -p -- "$(dirname -- "$target")" &&
        unfinished=$(mktemp -- "$target.XXXXXX") &&
        cat >"$unfinished" &&
        chmod -- "$mode" "$unfinished" &&
        mv -f -- "$unfinished" "$target" &&
        unfinished=
}

unfinished=
discard() {
    rm -f -- ${unfinished:+"$unfinished"}
    unfinished=
}
trap discard EXIT

# systemd has no translations, so the description comes in one language.
service_unit() {
    local text description
    text=$(<"$repository/data/$service") || return
    description=${text#*$'\nDescription='}
    description=${description%%$'\n'*}
    printf '%s\n' "${text/"$description"/"$(say service)"}"
}

# The entry for the launcher, with the whole path of the program: the launcher may
# not find ~/.local/bin. Three rules apply to it, one after the other: a percent
# sign counts double, inside of the quotes some characters need a backslash, and in
# the file every backslash counts double.
launcher_entry() {
    local text path=$bin_dir/ledgedeck character
    text=$(<"$repository/data/$window.desktop")
    path=${path//%/%%}
    for character in '\' '"' '`' '$'; do
        path=${path//"$character"/"\\$character"}
    done
    path=${path//'\'/'\\'}
    printf '%s\n' "${text/$'\n'Exec=ledgedeck /$'\n'Exec="\"$path\" "}"
}

# Only if there is a cache already. A new one would hide every icon that others
# install later without telling it.
refresh_icons() {
    if [[ -e $icon_theme/icon-theme.cache ]] &&
        command -v gtk4-update-icon-cache >/dev/null; then
        gtk4-update-icon-cache --quiet --force --ignore-theme-index "$icon_theme" ||
            say icon-later >&2
    fi
}

# Comes last and is no reason to fail: the deck is running without it.
add_to_launcher() {
    if place "$icon" 644 <"$repository/data/icons/ledgedeck.svg"; then
        refresh_icons
    else
        say no-icon >&2
        discard
    fi
    local text
    if text=$(launcher_entry) && place "$entry" 644 <<<"$text"; then
        say settings
    else
        say no-entry >&2
        say settings-command "$bin_dir/ledgedeck"
    fi
}

install_deck() {
    local text
    command -v cargo >/dev/null || missing program cargo rust
    check_rust
    command -v pkg-config >/dev/null || missing program pkg-config pkgconf
    pkg-config --atleast-version=1.3 gtk4-layer-shell-0 2>/dev/null ||
        missing library 'gtk4-layer-shell 1.3' gtk4-layer-shell
    pkg-config --atleast-version=1.9 libadwaita-1 2>/dev/null ||
        missing library 'libadwaita 1.9' libadwaita
    pkg-config --exists libpulse 2>/dev/null || missing any-library libpulse libpulse
    systemctl --user show --property=Version >/dev/null || fail no-systemd

    say building
    cargo build --release --locked --manifest-path "$repository/Cargo.toml" \
        --target-dir "$repository/target" ||
        fail build-failed

    place "$bin_dir/ledgedeck" 755 <"$repository/target/release/ledgedeck"
    text=$(service_unit)
    place "$unit_dir/$service" 644 <<<"$text"
    systemctl --user daemon-reload || fail not-reloaded
    systemctl --user enable --quiet "$service" || fail not-enabled

    if systemctl --user is-active --quiet graphical-session.target; then
        # A deck that cannot run has ended after the 3 seconds.
        { systemctl --user restart "$service" && sleep 3 &&
            systemctl --user is-active --quiet "$service"; } || fail not-running
        say running
    else
        say starts-later
    fi
    add_to_launcher

    if [[ :$PATH: != *":$bin_dir:"* ]]; then
        say not-in-path "$bin_dir" "$bin_dir"
    fi
}

remove_deck() {
    # Without a unit there is nothing to stop, such as at the second call.
    if [[ -e $unit_dir/$service ]]; then
        systemctl --user disable --now "$service" ||
            fail not-stopped
        rm -f -- "$unit_dir/$service"
        systemctl --user daemon-reload || fail not-forgotten
    fi
    rm -f -- "$entry" "$icon" "$bin_dir/ledgedeck"
    refresh_icons
    say removed "$config_home/ledgedeck" "$state_home/ledgedeck"
}

[[ $EUID -ne 0 ]] || fail root
case "$#:${1-}" in
    0:) install_deck ;;
    1:--remove | 1:--entfernen) remove_deck ;;
    1:-h | 1:--help | 1:--hilfe) say usage ;;
    *)
        say usage >&2
        exit 2
        ;;
esac
