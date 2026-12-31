# LedgeDeck

*[English](README.md) · Deutsch*

![LedgeDeck, ein Touch-Deck für den Corsair Xeneon Edge unter Linux](docs/images/title.webp)

Ein Touch-Deck für den Corsair Xeneon Edge unter Linux: Discord-Mikro, Medien, Programme und Home Assistant.
Der Edge ist ein breiter, flacher Touch-Monitor. Das Deck ist für Hyprland gemacht und immer nur einen Tipp entfernt.

![Das Deck: links Discord, Musik und Lautstärke, in der Mitte Tasten, rechts Home Assistant](docs/images/de/deck.png)

- **Discord:** Mikrofon und Ton ausschalten. Die Kacheln zeigen, was Discord bestätigt hat, nie eine
  Vermutung.
- **Tasten** für Programme, Workspaces und Befehle, auf beliebig vielen Seiten
- **Musik und Lautstärke** von allem, was gerade läuft
- **Home Assistant:** Lichter, Klima und Sensoren, in deiner Reihenfolge
- **Dein Spiel bleibt ungestört:** Ein Tipp nimmt ihm nicht den Tastaturfokus und bewegt die Maus nicht.
- **Ein Einstellungsfenster** für alles, und eine Textdatei für alle, denen das lieber ist
- **Deutsch und Englisch**, je nach Sprache deines Systems

LedgeDeck ist ein privates Projekt. Kein Produkt von Corsair und nicht mit Corsair verbunden. Dasselbe gilt für
Discord und Home Assistant.

## Was du brauchst

LedgeDeck ist für eine bestimmte Umgebung gemacht und läuft ohne sie nicht:

- **Einen Corsair Xeneon Edge**, auch per USB angeschlossen. Berührungen kommen über USB, ein Kabel nur für das
  Bild genügt also nicht. Das Deck erkennt den Edge am Namen und erscheint nie auf einem anderen Monitor.
- **Hyprland** mit seiner Lua-Konfiguration. Geprüft mit 0.57.2.
- **uwsm** und systemd. [uwsm](https://github.com/Vladimir-csp/uwsm) startet Hyprland als Sitzung von systemd, das
  jedes Arch Linux hat. Mit dieser Sitzung startet das Deck, und Programme startet es über uwsm.
- **Arch Linux oder eine Distribution, die darauf aufbaut.** Andere brauchen ebenso neue Pakete: Rust 1.95,
  GTK 4.22, libadwaita 1.9, gtk4-layer-shell 1.3.

Bisher lief LedgeDeck auf einem einzigen Rechner, mit einer Distribution, die auf Arch aufbaut. Ein frisch
installiertes System oder eine andere Distribution hat noch niemand ausprobiert.

Unter Arch Linux installiert das alles, was zum Bauen und Starten nötig ist:

```
sudo pacman -S --needed git base-devel rust hyprland uwsm gtk4-layer-shell libadwaita libpulse
```

Hast du schon `rustup`, lass `rust` weg: Die beiden Pakete schließen sich gegenseitig aus.

Wenn du magst:

- **Discord**, das normale Programm. Discord im Browser lässt sich nicht steuern. Discord als Flatpak ist nicht
  ausprobiert, und das Deck findet es wahrscheinlich nicht.
- **Home Assistant**, von deinem Rechner aus erreichbar
- **Einen Schlüsselbund**, wenn du Discord oder Home Assistant nutzt: Nur dort liegen die Anmeldungen. Hyprland
  bringt keinen mit. `sudo pacman -S gnome-keyring libsecret` installiert einen, und er muss beim Anmelden
  entsperrt werden. GDM und SDDM tun das normalerweise, alles andere erklärt das
  [ArchWiki](https://wiki.archlinux.org/title/GNOME/Keyring#Using_the_keyring) (englisch).
- **Noctalia 5.** Das Deck übernimmt die Farben, die Noctalia für GTK-Programme schreibt, und die Einstellungen
  bieten fertige Tasten an, etwa für Screenshots.

## Bevor du anfängst

- **Starte Hyprland über uwsm.** Wähle auf dem Anmeldebildschirm „Hyprland (uwsm-managed)“. Meldest du dich ohne
  Anmeldebildschirm an, zeigt das [Hyprland-Wiki](https://wiki.hypr.land/useful-utilities/uwsm/) (englisch), was du
  eintragen musst. Prüfe es danach:

  ```
  systemctl --user is-active graphical-session.target
  ```

  Da muss `active` stehen. Sonst lässt sich das Deck zwar installieren, startet aber nie.
- **Richte den Monitor ein.** Das Deck ist für 1920×540 gemacht, das ergibt sich bei einer Skalierung von 1,33.
  Andere Skalierungen sind nicht ausprobiert. `hyprctl monitors` zeigt, wie der Edge heißt, zum Beispiel `DP-2`.
  Trage diesen Namen in deine `~/.config/hypr/hyprland.lua` ein, an zwei Stellen:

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

  Der zweite Teil sagt Hyprland, dass der Touchscreen zu demselben Monitor gehört. Gibt es in deiner Datei schon
  einen Teil `input = {`, trage die Zeile mit `touchdevice` dort ein.
- **Mach `ledgedeck` im Terminal verfügbar.** Das Programm wird nach `~/.local/bin` installiert, und dort sucht
  nicht jede Shell. Die Zeile für deine Shell behebt das, ab dem nächsten Terminal:

  ```
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc    # bash
  echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc     # zsh
  fish_add_path ~/.local/bin                                  # fish
  ```

## Installieren und aktualisieren

Rufe das als normaler Benutzer auf, ohne `sudo`:

```
git clone https://github.com/seezy74/ledgedeck.git
cd ledgedeck
./install.sh
```

Das baut das Programm, was beim ersten Mal ein paar Minuten dauert, richtet es als Dienst deines Benutzers
ein und startet das Deck. Ab dann ist es nach jedem Anmelden von selbst da.

Zum Aktualisieren rufst du im selben Ordner `git pull` und `./install.sh` auf. Deine Konfiguration und die
Anmeldungen bleiben, wie sie sind. Ist dabei das Einstellungsfenster offen, schließe es und öffne es neu.

## Erste Schritte

Öffne im App-Starter **LedgeDeck-Einstellungen**, oder rufe im Terminal `~/.local/bin/ledgedeck settings` auf. Jede
Änderung ist sofort auf dem Deck, einen Knopf zum Speichern gibt es nicht. Strg+Z macht sie rückgängig.

![Das Einstellungsfenster mit dem Bereich „Tasten“](docs/images/de/settings-keys.png)

- **Tasten:** Mit + kommt eine neue Taste dazu, etwa für ein installiertes Programm. Ziehen sortiert um, auch
  auf eine andere Seite. Rechts änderst du Name, Symbol und was die Taste tut. Ist das Programm einer Taste
  nicht installiert, hat sie ein Warnzeichen.
- **Home Assistant:** Rechts wählst du Geräte aus, links sortierst und benennst du sie.
- **Verbindungen:** Hier verbindest du Discord und Home Assistant, siehst, ob sie gehen, liest das Protokoll
  und startest das Deck neu.

Auf dem Deck selbst:

- Wischen in der Mitte wechselt die Seite. Wischen auf einem Licht dimmt es.
- Die Taste „Deck ausblenden“ macht Platz für die Fenster darunter. Ein Pfeil am unteren Rand holt das Deck
  zurück.
- `ledgedeck toggle` macht dasselbe. Für ein Tastenkürzel kannst du in deine Hyprland-Konfiguration zum
  Beispiel das eintragen:

  ```lua
  hl.bind(mainMod .. " + F12", hl.dsp.exec_cmd("~/.local/bin/ledgedeck toggle"))
  ```

## Discord verbinden

Öffne in den Einstellungen „Verbindungen“ und klicke bei Discord auf „Einrichten“. Das Fenster führt dich
hindurch und gibt dir alles, was du kopieren musst. Das dauert etwa zwei Minuten:

1. Du legst im [Entwicklerportal](https://discord.com/developers/applications) von Discord eine kleine eigene
   App an. Das ist kostenlos.
2. Du trägst dort die Weiterleitung `http://127.0.0.1` ein und schaltest „Public Client“ ein.
3. Du kopierst die „Application ID“ in die Einstellungen.
4. Discord fragt, ob deine App Zugriff bekommen darf, und du stimmst zu.

**Warum eine eigene App?** Solange Discord eine App nicht freigegeben hat, können nur die Leute auf ihrer
[Liste von Testern](https://docs.discord.com/developers/topics/rpc) damit Discord steuern, und dort ist Platz für 50.
Eine gemeinsame App für alle ginge deshalb nicht, deine eigene geht bei dir aber. Das heißt auch: LedgeDeck ist
darauf angewiesen, dass Discord diese Tür offen lässt.

**Du brauchst kein Geheimnis.** Das Portal zeigt auch ein „Client Secret“. LedgeDeck braucht es nicht, trage es
also nirgends ein.

Im Terminal macht `ledgedeck setup discord` dasselbe.

## Home Assistant verbinden

Öffne in den Einstellungen „Verbindungen“ und klicke bei Home Assistant auf „Einrichten“. Du brauchst zwei
Dinge:

- die Adresse, so wie im Browser bis zum ersten „/“ nach dem Namen, zum Beispiel `http://192.168.1.20:8123`
- ein „langlebiges Zugriffstoken“, das du in deinem Profil in Home Assistant unter „Sicherheit“ erstellst

Am besten meldest du dich dafür in Home Assistant als eigener Benutzer ohne Administratorrechte an und erstellst
das Token dort. Mit `http://` geht alles unverschlüsselt durch dein Heimnetz, auch das Token.

LedgeDeck schickt das Token nur an die Adresse, für die du es eingegeben hast. Ändert sich die Adresse, und sei es
nur von `https://` zu `http://`, meldest du dich neu an.

Danach wählst du unter „Home Assistant“ deine Geräte aus. Was unter der Linie steht, siehst du auf dem Deck
erst nach dem Wischen.

![Das Einstellungsfenster mit dem Bereich „Home Assistant“](docs/images/de/settings-home-assistant.png)

Im Terminal macht `ledgedeck setup home-assistant` dasselbe, und `ledgedeck ha list` zeigt alle Geräte mit ihren
IDs.

## Die Konfigurationsdatei

Alles außer den Anmeldungen steht in `~/.config/ledgedeck/config.toml`. Du kannst die Datei auch selbst
bearbeiten, sogar während das Einstellungsfenster offen ist. Deine Kommentare bleiben erhalten, und Änderungen
gelten, sobald du speicherst.

```toml
[[page]]                       # eine Seite, höchstens 18 Tasten
name = "Spiele"

[[page.key]]                   # eine Taste auf dieser Seite
label = "Steam"
icon = "steam"                 # Name eines Symbols, Pfad (PNG, SVG) oder ein bis zwei Zeichen
action = { type = "launch", command = ["steam"] }
# hold = true                  # halten statt tippen

[home]
url = "http://192.168.1.20:8123"
entities = [                   # in dieser Reihenfolge auf dem Deck
  "climate.wohnzimmer",
  "light.decke",
  "sensor.luftfeuchte",
]

[home.names]                   # eigene Namen auf dem Deck
"sensor.luftfeuchte" = "Bad"
```

- Alle Arten von Aktionen stehen oben in der Datei. Passwörter gehören nicht hinein.
- Ist etwas falsch, bleibt die letzte gültige Fassung aktiv, und das Deck nennt Zeile und Grund. Ist die Datei
  schon beim Start fehlerhaft, bleiben auch Discord und Home Assistant aus, bis du den Fehler behebst.
- Jedes Mal, wenn du das Einstellungsfenster öffnest, sichert es die Datei vor seiner ersten Änderung als
  `config.toml.bak`. Die Sicherung vom Mal davor wird dabei ersetzt.
- Ein Programm, das der Dienst nicht findet, etwa in `~/.local/bin`, braucht den vollen Pfad:
  `command = ["/home/du/.local/bin/programm"]`, ohne `~`.

## So ist dein Mikrofon geschützt

Der schlimmste Fehler des Decks wäre, „Stumm“ zu zeigen, während andere dich hören. Deshalb arbeitet es so:

- **Es zeigt nur, was Discord bestätigt hat.** Kommt auf einen Tipp 2 Sekunden lang keine Antwort, steht auf der
  Kachel „Nicht bestätigt“.
- **Es fragt Discord alle 5 Sekunden noch einmal.** Hängt Discord, kann ein altes „Stumm“ bis zu 7 Sekunden
  stehen bleiben, dann wird die Kachel grau. Hängt das Deck selbst, kann es etwa eine halbe Minute dauern, bis es
  sich beendet und neu startet.
- **Es schaltet dein Mikrofon nie von selbst ein.** Stumm schaltet es dagegen schon: War das Mikrofon zuletzt
  stumm, schaltet das Deck es nach jedem Verbinden wieder stumm, auch wenn du es inzwischen in Discord geöffnet
  hast. Öffnet es sich in den ersten 5 Sekunden danach, nimmt das Deck das noch einmal zurück. Beim zweiten Mal
  bleibt es offen.
- **Ein Tipp öffnet das Mikrofon nicht aus Versehen.** Wurde dein Mikrofon kurz vor deinem Tipp stumm, öffnet der
  Tipp es nicht wieder. Beim Stummschalten gibt es keine solche Wartezeit: Sobald auf der Kachel „An“ steht,
  schaltet ein Tipp stumm.

Die Kacheln schalten nur in Discord. Andere Programme können dein Mikrofon weiter benutzen.

## Bekannte Fehler

Beide liegen in Hyprland, nicht im Deck. Einzelheiten stehen in
[docs/bekannte-fehler.md](docs/bekannte-fehler.md).

- **Kein Tippen, solange ein Spiel die Maus festhält**, zum Beispiel wenn du die rechte Maustaste hältst, um die
  Kamera zu drehen. Nach dem Loslassen geht es normal weiter.
- **Tippen bei offenem Noctalia-Fenster trifft ein anderes Programm.** Ist etwa das Kontrollzentrum offen,
  schließt der nächste Tipp auf dem Deck nur dieses Fenster. Zusätzlich landet er als Klick in dem Fenster, über
  dem die Maus gerade steht. Schließe das Kontrollzentrum deshalb besser mit Maus oder Tastatur.

Auch gut zu wissen:

- Discord lässt etwa zwei neue Verbindungen pro Minute zu. Nach mehreren Neustarts hintereinander dauert
  „Verbinde …“ deshalb länger.
- Cover zeigt das Deck nur aus lokalen PNG- und JPEG-Dateien, sonst ein Notensymbol.
- Fenster auf einem Workspace, der auf dem Edge liegt, sind unter dem Deck. Blende es dafür aus.

## Datenschutz

Es gibt keine Telemetrie und keine Suche nach Updates. LedgeDeck verbindet sich mit:

- dem Discord-Programm auf deinem Rechner, und mit `discord.com`, um dich anzumelden und die Anmeldung zu
  erneuern
- deinem Home Assistant, unter der Adresse, die du eingetragen hast

Beides erst, wenn du es eingerichtet hast. Beim Bauen werden außerdem Bibliotheken von crates.io geladen.

| Was | Wo |
|---|---|
| Tasten, Seiten, gewählte Geräte, Application ID, Adresse von Home Assistant | `~/.config/ledgedeck/` |
| Ob Mikrofon und Ton zuletzt aus waren | `~/.local/state/ledgedeck/` |
| Anmeldungen für Discord und Home Assistant | nur im Schlüsselbund |
| Meldungen, auch die Fehlerausgabe von Befehlen, die fehlschlagen | das Protokoll von systemd |

## Wenn etwas nicht geht

Grau heißt: Das Deck kennt den Zustand gerade nicht, und ein Tipp bewirkt nichts.

| Auf dem Deck | Bedeutung |
|---|---|
| „Verbinde …“ | Das kann bei Discord eine halbe Minute dauern. |
| „Nicht verbunden“ | Discord läuft nicht oder antwortet nicht. Das Deck versucht es von selbst weiter. |
| „Home Assistant nicht erreichbar“ | Home Assistant läuft nicht oder ist nicht zu erreichen. Prüfe die Adresse in den Einstellungen unter „Verbindungen“ und dein Netzwerk. Das Deck versucht es von selbst weiter. |
| „Neu anmelden“ | Es gibt noch keine Anmeldung, sie gilt nicht mehr, oder die Adresse von Home Assistant hat sich geändert. Öffne die Einstellungen, „Verbindungen“. |
| „Nicht erreichbar“ auf einer Kachel | Home Assistant erreicht dieses eine Gerät nicht. |
| „Fehlgeschlagen“ auf einer Taste | Das Programm oder der Befehl ließ sich nicht starten oder endete mit einem Fehler. Der Grund steht im Protokoll. |
| „Xeneon Edge nicht angeschlossen“ im Protokoll | Hyprland sieht den Monitor nicht. Prüfe es mit `hyprctl monitors`. |

In den Einstellungen unter „Verbindungen“ findest du den Zustand beider Verbindungen, das Protokoll und einen
Knopf zum Neustarten. Im Terminal geht das so:

```
journalctl --user -u ledgedeck -n 50
systemctl --user restart ledgedeck
```

Stürzt das Deck mehrmals ab, wartet der Dienst vor jedem Neustart länger, höchstens 30 Sekunden.

## Entfernen

```
./install.sh --entfernen
```

Konfiguration und Anmeldungen bleiben. Das Skript zeigt, wie du auch sie löschst und wo du den Zugang in
Discord und Home Assistant beendest.

## Mithelfen und übersetzen

Fehlerberichte sind willkommen. Schreibe bitte die Version (`ledgedeck --version`), die Version von Hyprland und
die Zeilen aus dem Protokoll dazu, und sieh vorher nach, ob darin etwas Privates steht.

Fast alle Texte stehen in zwei Dateien. [i18n/README.md](i18n/README.md) (englisch) erklärt, wie du sie verbesserst,
wo die übrigen stehen und wie du eine Sprache hinzufügst. So prüfst du eine Änderung am Programm:

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Die Tests brauchen `dbus-daemon`, `dbus-run-session` und `bwrap`, unter Arch Linux in den Paketen `dbus` und
`bubblewrap`. In einem Container schlagen vielleicht einige fehl.

`cargo test --test audio -- --ignored` prüft auch die Lautstärke an einem eigenen PipeWire in einem temporären
Ordner. Das braucht `pipewire`, `pactl` und `pw-metadata`.

## Lizenz

LedgeDeck steht unter der [MIT-Lizenz](LICENSE).

Die meisten Symbole in den Bildern auf dieser Seite stammen aus dem
[Symbolthema Adwaita](https://gitlab.gnome.org/GNOME/adwaita-icon-theme) des GNOME-Projekts (CC BY-SA 3.0). Sie sind
kein Teil von LedgeDeck, das die Symbole deines eigenen Themas zeigt.

Das Titelbild ist eine Illustration. Die Logos von Linux, Hyprland und Rust darin gehören ihren Inhabern, die mit
LedgeDeck nichts zu tun haben.
