# The German texts. What the comments in ../en/ledgedeck.ftl explain is not
# repeated here. See ../README.md for the glossary.

### The command line

cli-about = Touch-Deck für den Xeneon Edge. Ohne Befehl startet das Deck
cli-toggle = Blendet das laufende Deck aus oder wieder ein
cli-settings = Öffnet das Fenster mit den Einstellungen
cli-setup = Richtet die Anmeldung bei einem Dienst ein
cli-setup-discord = Verbindet das Deck mit Discord, Schritt für Schritt
cli-setup-home-assistant = Verbindet das Deck mit Home Assistant, Schritt für Schritt
cli-ha = Zeigt, was es in Home Assistant gibt
cli-ha-list = Listet Lichter, Klimageräte und Sensoren auf, ohne etwas zu schalten
cli-help-command = Zeigt diese Hilfe oder die zu einem Befehl
cli-help-option = Zeigt diese Hilfe
cli-version-option = Zeigt die Version
cli-usage = Aufruf:
cli-commands = Befehle
cli-options = Optionen
cli-command-name = BEFEHL
cli-error-unknown-command = Den Befehl „{ $command }“ gibt es nicht.
cli-error-unknown-argument = Die Angabe „{ $argument }“ gehört hier nicht hin.
cli-error-extra-value = Nach „{ $option }“ gehört nichts, auch nicht „{ $value }“.
cli-error-other = So lässt sich LedgeDeck nicht aufrufen.
cli-error-similar = Meinst du „{ $suggestion }“?
cli-error-help = Mit „--help“ siehst du, was möglich ist.

### The program itself

error = Fehler: { $reason }
core-dumps-stay-on = Speicherabbilder lassen sich nicht abschalten: { $error }
already-running = LedgeDeck läuft schon. Das Deck ist jetzt eingeblendet.
not-running = LedgeDeck läuft nicht.
no-answer-from-deck = LedgeDeck antwortet nicht
no-state-directory = Weder XDG_STATE_HOME noch HOME ist gesetzt
no-config-directory = Weder XDG_CONFIG_HOME noch HOME ist gesetzt
variable-not-set = { $name } ist nicht gesetzt
login-used-now = Das laufende Deck verbindet sich jetzt neu.
login-used-later = Das Deck läuft gerade nicht. Es verbindet sich beim nächsten Start.
login-not-passed-on = Das laufende Deck war nicht erreichbar ({ $error }). Bitte starte es einmal neu.
no-display = Kein Bildschirm: Das Deck braucht eine Wayland-Sitzung
no-display-connection = Keine Verbindung zum Bildschirm
no-layers = Der Bildschirmverwalter unterstützt keine Ebenen (wlr-layer-shell)
no-session-bus = Keine Verbindung zum Sitzungsbus
session-bus-silent = Der Sitzungsbus antwortet nicht
session-bus-unclear = Der Sitzungsbus antwortet unverständlich
backend-not-starting = Der Hintergrunddienst startet nicht
backend-stopped = Der Hintergrunddienst läuft nicht mehr
backend-silent = Der Hintergrunddienst reagiert nicht, die Anzeige gilt nicht mehr
backend-given-up = Der Hintergrunddienst reagiert seit über 30 Sekunden nicht. Das Deck beendet sich, damit der Dienst es neu startet
interface-given-up = Die Oberfläche reagiert seit über 30 Sekunden nicht. Das Deck beendet sich, damit der Dienst es neu startet
timed-out = Zeitüberschreitung

### On the deck: states that several tiles have

state-on = An
state-off = Aus
state-open = Offen
state-closed = Geschlossen
state-home = Zuhause
state-not-home = Unterwegs
state-unavailable = Nicht erreichbar

### On the deck: Discord

discord-mic = Discord-Mikro
discord-sound = Discord-Ton
discord-mic-on = An
discord-mic-muted = Stumm
discord-sound-on = An
discord-sound-deafened = Aus
discord-connecting = Verbinde …
discord-not-connected = Nicht verbunden
discord-sign-in = Neu anmelden
discord-switching = Schaltet …
discord-unconfirmed = Nicht bestätigt
open-settings = Einstellungen öffnen
or-setup-discord = oder: ledgedeck setup discord

### On the deck: media and volume

media-nothing = Keine Wiedergabe
media-playing = Läuft
media-paused = Pausiert
volume-no-device = Kein Gerät
volume-muted = Stumm

### On the deck: Home Assistant

home-set-up = Home Assistant einrichten
home-no-devices = Keine Geräte ausgewählt
home-sign-in = Neu anmelden: Einstellungen öffnen
home-connecting = Verbinde mit Home Assistant …
home-unavailable = Home Assistant nicht erreichbar
climate-setting = Wird gesetzt …
or-setup-home-assistant = oder: ledgedeck setup home-assistant
or-ha-list = oder: ledgedeck ha list

### On the deck: keys and pages

key-failed = Fehlgeschlagen
config-notice = Konfiguration fehlerhaft – { $error }

### The log of the interface

config-invalid-log = Konfiguration ungültig: { $error }
edge-waiting = Xeneon Edge nicht angeschlossen, das Deck wartet darauf
edge-found = Xeneon Edge gefunden
edge-removed = Xeneon Edge entfernt
theme-not-watched = Farbschema wird nicht beobachtet: { $error }
symbol-too-slow = Das Symbol { $path } ist zu aufwendig

### Keys and what they start

action-failed = Aktion fehlgeschlagen: { $error }
key-too-late = Taste verworfen, weil sie zu spät ankam
command-empty = Der Befehl ist leer
hyprctl-silent = hyprctl antwortet nicht
hyprctl-not-starting = hyprctl lässt sich nicht starten
workspace-not-switched = Workspace nicht gewechselt, hyprctl ({ $status }): { $output } { $errors }
program-not-starting = { $name } lässt sich nicht starten
program-without-stderr = stderr fehlt
program-output-not-taken = Ausgaben von { $name } werden nicht abgenommen: { $error }
program-lost = { $name } ging verloren
program-lost-because = { $name } ging verloren: { $error }
program-failed = { $name } endete mit Fehler ({ $status }): { $output }
program-ended = { $name } beendet ({ $status })

### Hyprland

monitor-not-restored = Aktiver Monitor nicht zurückgestellt: { $error }
monitor-still-active = Der Monitor des Decks ist noch aktiv
hyprland-silent = Hyprland antwortet nicht
hyprland-given-up = Nach { $milliseconds } ms aufgegeben
hyprland-unexpected = Unerwartete Antwort von Hyprland
hyprland-says = Hyprland meldet: { $error }
hyprland-unavailable = Hyprland ist nicht erreichbar

### Sound and media

audio-lost = Verbindung zum Audioserver verloren
audio-no-volume = Keine Lautstärkeanzeige: { $error }
audio-no-mainloop = kein Mainloop
audio-no-context = kein Kontext
audio-unavailable = Der Audioserver ist nicht erreichbar
media-bus-lost = Verbindung zum Sitzungsbus verloren
media-not-shown = Keine Medienanzeige: { $error }
media-no-players = Keine Liste der Medienspieler: { $error }
media-key-too-late = Medientaste verworfen, weil sie zu spät ankam
media-call-failed = { $player }: { $method } fehlgeschlagen: { $error }
media-player-silent = { $player } antwortet nicht: { $error }

### The keyring

keyring-unavailable = Der Schlüsselbund ist nicht erreichbar
keyring-no-default = Es gibt keinen Standard-Schlüsselbund
keyring-locked = Der Schlüsselbund ist gesperrt
keyring-not-unlocked = Der Schlüsselbund wurde nicht entsperrt
keyring-silent = Der Schlüsselbund antwortet nicht
keyring-no-search = Der Schlüsselbund lässt sich nicht durchsuchen
keyring-keeps-entry = Der Schlüsselbund gibt den Eintrag nicht heraus
keyring-not-text = Der Eintrag im Schlüsselbund ist kein Text
keyring-refuses-entry = Der Schlüsselbund nimmt den Eintrag nicht an
keyring-not-deleted = Der Schlüsselbund löscht den Eintrag nicht

### The configuration file: what is wrong with it

config-line = Zeile { $line }: { $reason }
config-not-text = Die Datei ist kein UTF-8-Text.
config-unreadable = Die Datei lässt sich nicht lesen: { $error }
config-not-created = { $path } lässt sich nicht anlegen
config-is-invalid = Die Konfiguration ist ungültig
config-duplicate = Ein Eintrag oder Abschnitt kommt doppelt vor.
config-not-toml = Das ist kein gültiges TOML. Prüfe Anführungszeichen, Klammern, Kommas und „=“.
config-page-no-section = Eine Seite muss ein Abschnitt mit Einträgen sein.
config-key-no-section = Eine Taste muss ein Abschnitt mit Einträgen sein.
config-field-no-section = „{ $field }“ muss ein Abschnitt mit Einträgen sein.
config-unknown-entry = Unbekannter Eintrag „{ $entry }“. Erlaubt sind: { $allowed }.
config-missing-entry = Der Eintrag „{ $field }“ fehlt.
config-no-list = „{ $field }“ muss eine Liste sein.
config-no-text = „{ $field }“ erwartet Text in Anführungszeichen.
config-no-page = Die Datei enthält keine Seite ([[page]]).
config-too-many-keys = Die Seite „{ $page }“ hat { $count } Tasten, erlaubt sind höchstens { $most }.
config-hold = „hold“ erwartet true oder false.
config-workspace-empty = Der Name des Workspace ist leer.
config-unknown-action = Unbekannte Aktion „{ $action }“. Erlaubt sind: launch, run, workspace, hide-deck, settings.
config-command-empty = Der Befehl ist leer.
config-lists-and-entities = „{ $list }“ und „entities“ gehen nicht zusammen. Trage alle Geräte in „entities“ ein.
config-id-not-shown = „{ $id }“ kann das Deck nicht zeigen: Eine ID beginnt mit „climate.“, „light.“ oder „sensor.“.
config-id-twice = „{ $id }“ steht doppelt in „entities“.
config-id-wrong-list = „{ $id }“ passt nicht zu { $list }: Dort stehen nur IDs, die mit „{ $domain }.“ beginnen.
config-id-without-quotes = Die ID gehört in Anführungszeichen, zum Beispiel "light.wohnzimmer" = "Decke".
config-names-waiting = Namen in [home.names], deren Gerät nicht ausgewählt ist: { $ids }
config-name-empty = Der Name für „{ $id }“ ist leer.
config-name-too-long = Der Name für „{ $id }“ ist zu lang, erlaubt sind höchstens { $most } Zeichen.

### The configuration file: changing and watching it

config-changed = Die Konfiguration wurde inzwischen geändert.
config-no-access = Die Konfiguration lässt sich nicht lesen oder schreiben: { $error }
config-change-invalid = Eine Änderung passt nicht in die Konfiguration: { $error }
config-path-unreadable = { $path } lässt sich nicht lesen
config-change-impossible = Die Änderung lässt sich nicht eintragen.
config-change-lost-pages = Die Änderung lässt sich nicht eintragen (Seiten).
config-change-lost-discord = Die Änderung lässt sich nicht eintragen (Discord).
config-change-lost-home = Die Änderung lässt sich nicht eintragen (Home Assistant).
config-changes-unseen = Änderungen werden nicht erkannt: { $error }
config-path-without-name = Der Pfad der Konfiguration hat keinen Dateinamen
config-watch-error = Fehler beim Beobachten der Konfiguration: { $error }
config-not-watched = { $path } lässt sich nicht beobachten

### Two changes to the same configuration

merge-device-gone = Das Gerät „{ $name }“ gibt es in der Datei nicht mehr.
merge-device-deleted = Das Gerät „{ $name }“ wurde in der Datei geändert und hier gelöscht.
merge-page-gone = Die Seite „{ $name }“ gibt es in der Datei nicht mehr.
merge-page-deleted = Die Seite „{ $name }“ wurde in der Datei geändert und hier gelöscht.
merge-key-gone = Die Taste „{ $name }“ gibt es in der Datei nicht mehr.
merge-key-deleted = Die Taste „{ $name }“ wurde in der Datei geändert und hier gelöscht.
merge-key-changed-twice = Die Taste „{ $name }“ wurde hier und in der Datei geändert.

### Signing in, in the terminal and in the settings

login-aborted = Abgebrochen, es wurde nichts geändert.
login-question-default = { $name } (Eingabetaste für { $default }):
login-question = { $name }:
login-question-hidden = { $name } (unsichtbar, einfügen und Eingabetaste):
login-no-hidden-input = Das Terminal erlaubt keine verdeckte Eingabe
login-old-not-restored =
    { $error }

    Außerdem kam der bisherige Zugang nicht in den Schlüsselbund zurück. Melde dich deshalb danach noch einmal an. { $second }
login-new-not-removed =
    { $error }

    Außerdem ließ sich der neue Zugang nicht wieder aus dem Schlüsselbund löschen. Melde dich deshalb danach noch einmal an. { $second }
login-directory-not-opened = { $path } lässt sich nicht öffnen
login-other-is-stored = Gerade wird eine andere Anmeldung gespeichert. Bitte versuche es noch einmal.
login-config-invalid = Die Konfiguration { $path } enthält einen Fehler. Bitte behebe ihn zuerst. { $error }

### Signing in to Discord

discord-guide =
    LedgeDeck mit Discord verbinden

    Discord lässt sich nur über eine eigene kleine „App“ steuern. Du legst sie einmal
    an, das dauert etwa zwei Minuten. Hast du sie schon, geh direkt zu Schritt 7.

      1. Öffne im Browser https://discord.com/developers/applications und melde dich an.
      2. Klicke auf „New Application“, gib als Namen zum Beispiel LedgeDeck ein und
         bestätige mit „Create“.
      3. Klicke links auf „OAuth2“.
      4. Klicke bei „Redirects“ auf „Add Redirect“ und trage genau das ein:
         http://127.0.0.1
      5. Schalte „Public Client“ ein.
      6. Klicke unten auf „Save Changes“. Ohne Speichern klappt die Anmeldung nicht.
      7. Klicke links auf „General Information“ und kopiere die „Application ID“.

    Das „Client Secret“ brauchst du nicht. Gib es nirgends ein.
discord-id-name = Application ID
discord-id-digits = Die Application ID besteht nur aus Ziffern.
discord-wait-connection =
    Verbindung zu Discord wird aufgebaut. Das kann eine halbe Minute dauern, weil
    Discord neue Verbindungen bremst. Bitte warte so lange.
discord-wait-consent =
    Wechsle jetzt zu Discord. Dort fragt ein Fenster, ob deine App zugreifen darf.
    Klicke auf „Autorisieren“. Du hast dafür zwei Minuten Zeit.
discord-wait-login = Freigabe erhalten. Die Anmeldung wird abgeschlossen …
discord-done =
    Fertig. Discord meldet gerade: Mikro { $mic ->
        [muted] stumm
       *[on] an
    }, Ton { $sound ->
        [deafened] aus
       *[on] an
    }.
discord-no-random = Das System liefert keine Zufallszahlen
discord-refused-terminal = { $error }. Hast du im Fenster auf „Abbrechen“ geklickt? Dann starte `ledgedeck setup discord` einfach noch einmal.
discord-refused-window = { $error }. Hast du im Fenster auf „Abbrechen“ geklickt? Dann versuche es einfach noch einmal.
discord-rejected = Discord hat die Anmeldung abgelehnt. Prüfe unter „OAuth2“ in deiner App, ob „Public Client“ eingeschaltet und gespeichert ist, und versuche es noch einmal.
discord-try-later = { $reason }. Bitte versuche es später noch einmal.
discord-try-again = { $error }. Bitte versuche es noch einmal.
discord-start-first = Discord läuft nicht. Starte Discord, melde dich dort an und versuche es noch einmal.
discord-blocked =
    Discord antwortet nicht. Dafür gibt es zwei übliche Gründe:
      - Discord bremst neue Verbindungen. Warte eine Minute und versuche es noch einmal.
      - Dort ist noch ein Freigabefenster offen, manchmal hinter anderen Fenstern.
        Schließe es und versuche es noch einmal.
    Hilft beides nicht, beende Discord ganz (Rechtsklick auf das Symbol in der Leiste,
    „Discord beenden“) und starte es neu.
discord-redirect-missing =
    In deiner Discord-App fehlt die Weiterleitung. So behebst du das:
      1. Öffne https://discord.com/developers/applications und klicke deine App an.
      2. Klicke links auf „OAuth2“.
      3. Unter „Redirects“ muss genau http://127.0.0.1 stehen, ohne Schrägstrich am Ende.
      4. Klicke unten auf „Save Changes“.
discord-redirect-again-terminal = Starte danach `ledgedeck setup discord` noch einmal.
discord-redirect-again-window = Versuche es danach noch einmal.
discord-unknown-id = Discord kennt diese Application ID nicht. Kopiere sie noch einmal aus „General Information“; sie besteht nur aus Ziffern.

### The connection to Discord: errors and log

discord-not-running = Discord läuft nicht
discord-takes-nobody = Discord nimmt gerade keine Verbindung an. Es bremst neue Verbindungen, oder dort ist noch ein Fenster offen
discord-silent = Discord antwortet nicht
discord-closed-code = Discord hat die Verbindung beendet (Code { $code })
discord-closed = Discord hat die Verbindung beendet
discord-refuses-code = Discord hat eine Anfrage abgelehnt (Code { $code })
discord-refuses = Discord hat eine Anfrage abgelehnt
discord-disturbed = Die Verbindung zu Discord ist gestört ({ $kind })
discord-too-long = Discord hat eine zu große Nachricht geschickt
discord-unreadable = Discord hat eine unlesbare Nachricht geschickt
discord-service-status = Der Anmeldedienst von Discord antwortet mit { $status }
discord-service-unclear = Der Anmeldedienst von Discord antwortet unverständlich
discord-service-unavailable = Der Anmeldedienst von Discord ist nicht erreichbar: { $error }
discord-not-signed-in = Das Deck ist nicht bei Discord angemeldet. Bitte in den Einstellungen oder mit `ledgedeck setup discord` neu anmelden
discord-login-expired = Der Zugang zu Discord ist abgelaufen oder widerrufen. Bitte in den Einstellungen oder mit `ledgedeck setup discord` neu anmelden
discord-login-refused = Discord nimmt auch den erneuerten Zugang nicht an: { $error }. Bitte in den Einstellungen oder mit `ledgedeck setup discord` neu anmelden
discord-old-login-holds = { $reason }. Der bisherige Zugang gilt noch
discord-renewed-login-fails = Keine Anmeldung trotz erneuertem Zugang: { $error }
discord-old-login-fails = Keine Anmeldung mit dem bisherigen Zugang: { $error }
discord-no-access-to-login = Kein Zugriff auf die Anmeldung bei Discord: { $error }
discord-log-offline = Discord: nicht verbunden
discord-log-connecting = Discord: verbindet
discord-log-online = Discord: verbunden
discord-log-needs-login = Discord: Anmeldung nötig
discord-log-connected = Mit Discord verbunden
discord-tap-too-late = Tipp verworfen, weil er zu spät ankam
discord-tap-outdated = Tipp verworfen, weil sich der Zustand gerade geändert hat
discord-mute-restored = Das Mikrofon war zuletzt stumm und wird wieder stummgeschaltet
discord-mute-protected = Das Mikrofon hat sich nach dem Verbinden geöffnet und wird wieder stummgeschaltet
discord-change-unconfirmed = Discord hat die Änderung nicht bestätigt
discord-sent-restoration = An Discord: Wiederherstellung
discord-sent-affirmation = An Discord: Bekräftigung
discord-sent-tap = An Discord: Tipp
discord-sent-protection = An Discord: Schutz nach dem Verbinden
discord-mic-not-saved = Mikrofonzustand nicht gespeichert: { $error }

### Signing in to Home Assistant

hass-guide =
    LedgeDeck mit Home Assistant verbinden

    Das Deck braucht ein „langlebiges Zugriffstoken“. Das ist eine Art Passwort, das nur
    für das Deck gilt und das du in Home Assistant jederzeit wieder löschen kannst.

    Am besten legst du dafür zuerst unter „Einstellungen“, „Personen“ einen eigenen
    Benutzer ohne Administratorrechte an und meldest dich mit ihm im Browser an.

      1. Öffne Home Assistant im Browser.
      2. Klicke unten links auf dein Profilbild.
      3. Klicke oben auf „Sicherheit“.
      4. Klicke ganz unten bei „Langlebige Zugriffstoken“ auf „Token erstellen“ und gib
         als Namen zum Beispiel LedgeDeck ein.
      5. Kopiere das Token gleich, es wird nur dieses eine Mal angezeigt.

    Mit http:// gehen alle Daten, auch das Token, unverschlüsselt durch dein Heimnetz.
hass-address-name = Adresse
hass-address-question = Adresse, wie im Browser bis zum ersten „/“:
hass-address-hint = So wie im Browser bis zum ersten „/“.
hass-address-form = Die Adresse muss mit http:// oder https:// beginnen, zum Beispiel http://192.168.1.20:8123.
hass-address-form-brief = Die Adresse muss mit http:// oder https:// beginnen, zum Beispiel http://192.168.1.20:8123.
hass-address-with-login = Die Adresse darf keinen Benutzernamen und kein Passwort enthalten. Das Token gehört in den Schlüsselbund: Melde dich in den Einstellungen oder mit `ledgedeck setup home-assistant` an.
hass-token-name = Token
hass-token-name-for = Token für { $address }
hass-token-incomplete = Das ist kein vollständiges Token. Es besteht aus einer langen Zeile ohne Leerzeichen.
hass-wait-login = Die Anmeldung wird geprüft …
hass-done = Fertig. Das Deck kann sich bei Home Assistant { $version } anmelden.
hass-next-terminal = `ledgedeck ha list` zeigt, welche Geräte du in die Konfiguration eintragen kannst.
hass-next-window = Welche Geräte das Deck zeigt, wählst du im Bereich „Home Assistant“ aus.
hass-check-connection = Home Assistant ist nicht erreichbar. Prüfe, ob es läuft, ob dieser Rechner im selben Netz ist und ob die Adresse stimmt, auch die Zahl hinter dem Doppelpunkt (meist 8123).
hass-check-address = { $error }. Gib die Adresse so ein, wie sie im Browser steht, aber nur bis zum ersten „/“ nach dem Namen.
hass-token-rejected-terminal = Home Assistant hat das Token abgelehnt. Erstelle ein neues, kopiere es vollständig und starte `ledgedeck setup home-assistant` noch einmal.
hass-token-rejected-window = Home Assistant hat das Token abgelehnt. Erstelle ein neues, kopiere es vollständig und versuche es damit noch einmal.
hass-check-encryption = { $error }. Entweder beginnt die Adresse mit http:// statt https://, oder dieser Rechner kennt das Zertifikat nicht.
hass-try-again = { $error }. Bitte versuche es noch einmal.

### The connection to Home Assistant: errors and log

hass-unavailable = Home Assistant ist nicht erreichbar ({ $kind })
hass-somebody-else = Unter der Adresse antwortet kein Home Assistant
hass-somebody-else-status = Unter der Adresse antwortet kein Home Assistant (HTTP { $status })
hass-no-encryption = Die verschlüsselte Verbindung zu Home Assistant kommt nicht zustande
hass-rejects-token = Home Assistant lehnt das Token ab
hass-silent = Home Assistant antwortet nicht
hass-closed = Home Assistant hat die Verbindung beendet
hass-disturbed = Die Verbindung zu Home Assistant ist gestört ({ $kind })
hass-too-long = Home Assistant hat eine zu große Nachricht geschickt
hass-unreadable = Home Assistant hat eine unlesbare Nachricht geschickt
hass-refuses = Home Assistant hat eine Anfrage abgelehnt ({ $refusal })
hass-log-connected = Mit Home Assistant verbunden
hass-log-token-rejected = Home Assistant lehnt das Token ab. Bitte in den Einstellungen oder mit `ledgedeck setup home-assistant` neu anmelden
hass-log-token-missing = Das Token für Home Assistant fehlt. Bitte in den Einstellungen oder mit `ledgedeck setup home-assistant` neu anmelden
hass-log-other-address = Das gespeicherte Token für Home Assistant gehört zu einer anderen Adresse und wird deshalb nicht an { $address } gesendet. Wenn das dein Home Assistant ist, bitte in den Einstellungen oder mit `ledgedeck setup home-assistant` neu anmelden
hass-command-too-late = Befehl verworfen, weil er zu spät ankam
hass-not-switched = Home Assistant hat { $id } nicht geschaltet ({ $refusal })
hass-tap-outdated = { $id } hat sich vor dem Schalten geändert, der Tipp entfällt

### ledgedeck ha list

list-lights = Lichter
list-climate = Klima
list-sensors = Sensoren
list-id = Entity-ID
list-name = Name
list-area = Bereich
list-empty = Home Assistant hat keine Lichter, Klimageräte oder Sensoren.
list-incomplete =
    Hinweis: Home Assistant gibt diesem Benutzer nicht alle Angaben heraus. Bereiche können
    fehlen, und auch ausgeblendete Geräte können in der Liste stehen.
list-not-set-up = Home Assistant ist noch nicht eingerichtet. Bitte zuerst `ledgedeck setup home-assistant` ausführen.
list-other-address = Die Anmeldung bei Home Assistant gehört zu einer anderen Adresse. In der Konfiguration steht jetzt { $address }. Melde dich nur dann mit `ledgedeck setup home-assistant` neu an, wenn das dein Home Assistant ist.

### The settings window: the frame

window-title = LedgeDeck – Einstellungen
section-keys = Tasten
section-connections = Verbindungen
undo = Rückgängig (Strg+Z)
undo-step = Rückgängig: { $step } (Strg+Z)
redo = Wiederholen (Strg+Umschalt+Z)
redo-step = Wiederholen: { $step } (Strg+Umschalt+Z)
undo-button = Rückgängig
try-again = Erneut versuchen
button-back = Zurück
button-continue = Weiter
button-close = Schließen
button-copy = Kopieren
button-apply = Übernehmen
button-delete = Löschen
settings-need-display = Kein Bildschirm: Die Einstellungen brauchen eine grafische Sitzung
settings-no-style = Der Stil von libadwaita fehlt, die eigene gtk.css gilt auch hier

### The settings window: steps that can be undone

step-typing = Eingabe
step-several = Letzte Änderungen
step-key-added =
    { $named ->
        [no] Taste ohne Namen hinzugefügt
       *[yes] Taste „{ $name }“ hinzugefügt
    }
step-key-changed =
    { $named ->
        [no] Taste ohne Namen geändert
       *[yes] Taste „{ $name }“ geändert
    }
step-key-icon =
    { $named ->
        [no] Taste ohne Namen mit anderem Symbol
       *[yes] Taste „{ $name }“ mit anderem Symbol
    }
step-key-duplicated =
    { $named ->
        [no] Taste ohne Namen verdoppelt
       *[yes] Taste „{ $name }“ verdoppelt
    }
step-key-moved =
    { $named ->
        [no] Taste ohne Namen verschoben
       *[yes] Taste „{ $name }“ verschoben
    }
step-key-deleted =
    { $named ->
        [no] Taste ohne Namen gelöscht
       *[yes] Taste „{ $name }“ gelöscht
    }
step-key-renamed = Taste umbenannt
step-key-arguments = Zusätzliche Angaben geändert
step-key-hold = Halten nötig
step-key-tap = Halten nicht nötig
step-page-added = Seite hinzugefügt
step-page-renamed = Seite umbenannt
step-page-moved =
    { $named ->
        [no] Seite ohne Namen verschoben
       *[yes] Seite „{ $name }“ verschoben
    }
step-page-deleted =
    { $named ->
        [no] Seite ohne Namen gelöscht
       *[yes] Seite „{ $name }“ gelöscht
    }
step-device-added =
    { $named ->
        [no] Gerät ohne Namen hinzugefügt
       *[yes] Gerät „{ $name }“ hinzugefügt
    }
step-device-renamed = Gerät umbenannt
step-device-moved =
    { $named ->
        [no] Gerät ohne Namen verschoben
       *[yes] Gerät „{ $name }“ verschoben
    }
step-device-removed =
    { $named ->
        [no] Gerät ohne Namen entfernt
       *[yes] Gerät „{ $name }“ entfernt
    }

### The settings window: the configuration file

file-broken-title = Die Konfiguration ist fehlerhaft
file-broken = Die Datei ist fehlerhaft. { $error }
file-conflict-title = Die Datei wurde außerhalb geändert
file-conflict = Deine letzte Änderung hier ist noch nicht gespeichert. Welche Fassung soll gelten?
file-undecided = Die Datei wurde außerhalb geändert, und du hast noch nicht entschieden, welche Fassung gilt.
file-mine-invalid = Deine Fassung passt nicht mehr: { $reason }
file-gone-title = Die Datei gibt es nicht mehr
file-gone = Die Datei gibt es nicht mehr.
file-gone-advice = Du kannst sie mit den Einstellungen von hier neu anlegen. Eigene Kommentare fehlen dann vielleicht.
file-gone-now = Die Datei gibt es gerade nicht. Warte kurz und versuche es noch einmal.
file-still-broken = Die Datei wurde gerade geändert, ist aber noch fehlerhaft.
file-not-saved = Nicht gespeichert
file-slow = Das Schreiben dauert ungewöhnlich lange.
file-locked = Gerade lässt sich nichts ändern.
file-read-only = Die Datei oder ihr Ordner ist schreibgeschützt.
file-disk-full = Auf dem Datenträger ist kein Platz mehr.
file-no-program = Es gibt kein Programm für diese Datei.
file-open = Datei öffnen
file-restore = Sicherung wiederherstellen
file-create = Datei neu anlegen
file-keep-theirs = Fassung aus der Datei
file-keep-mine = Meine Fassung
file-reloaded = Die Datei wurde außerhalb geändert und neu geladen.
file-reloaded-steps = Die Datei wurde außerhalb geändert. Rückgängig beginnt jetzt von vorn.
file-reloaded-input = Die Datei wurde neu geladen und eine ungültige Eingabe verworfen.
file-restored = Sicherung wiederhergestellt. Die fehlerhafte Fassung ist jetzt die Sicherung.
file-restored-input = Sicherung wiederhergestellt und eine ungültige Eingabe verworfen.
input-discarded = Eine ungültige Eingabe wurde verworfen.
gone-key =
    { $named ->
        [no] Die Taste ohne Namen gibt es nicht mehr, die Datei wurde geändert.
       *[yes] Die Taste „{ $name }“ gibt es nicht mehr, die Datei wurde geändert.
    }
gone-page =
    { $named ->
        [no] Die Seite ohne Namen gibt es nicht mehr, die Datei wurde geändert.
       *[yes] Die Seite „{ $name }“ gibt es nicht mehr, die Datei wurde geändert.
    }
gone-device =
    { $named ->
        [no] Das Gerät ohne Namen gibt es nicht mehr, die Datei wurde geändert.
       *[yes] Das Gerät „{ $name }“ gibt es nicht mehr, die Datei wurde geändert.
    }
close-not-saved = Die letzte Änderung ist nicht gespeichert
close-invalid = Eine Eingabe ist ungültig und wird nicht gespeichert
close-invalid-where = Sie ist rot markiert.
close-both =
    { $reason }

    Eine Eingabe ist ungültig und wird nicht gespeichert.
close-stay = Zurück
close-anyway = Trotzdem schließen
file-not-opened = Die Datei lässt sich nicht öffnen: { $error }
file-not-restored = Die Sicherung ist nicht wiederhergestellt: { $error }
file-not-created = Die Datei ist nicht neu angelegt: { $error }
file-not-written = Eine Änderung ist nicht geschrieben: { $error }

### The settings window: pages and keys

keys-hint-move = Alt+Pfeile: verschieben   Alt+Bild: andere Seite
keys-hint-edit = Strg+D: verdoppeln   Entf: löschen
keys-count = { $count } von { $most } Tasten
keys-of-page =
    { $named ->
        [no] Tasten der Seite ohne Namen
       *[yes] Tasten der Seite „{ $name }“
    }
key-add = Taste hinzufügen
key-none = Wähle eine Taste, um sie zu bearbeiten, oder füge mit + eine neue hinzu.
key-none-selected = Keine Taste gewählt.
key-name = Name
key-icon = Symbol
key-icon-change = Symbol ändern
key-action-change = Aktion ändern
key-arguments = Zusätzliche Angaben
key-hold = Halten nötig
key-hold-hint = Löst erst aus, wenn du die Taste kurz gedrückt hältst
key-duplicate = Verdoppeln
key-duplicate-shortcut = Strg+D
key-delete-shortcut = Entf
key-gone = Diese Taste gibt es nicht mehr.
key-changed = Die Taste wurde inzwischen außerhalb geändert.
key-no-program = Diese Taste startet kein Programm mehr.
page-add = Seite hinzufügen
page-edit = Seite bearbeiten
page-edit-hint = Diese Seite umbenennen, verschieben oder löschen
page-rename = Umbenennen
page-left = Nach links
page-right = Nach rechts
page-list = Seiten
page-name = Name der Seite
page-unnamed = Ohne Namen
page-new = Neue Seite
page-new-number = Neue Seite { $number }
page-gone = Diese Seite gibt es nicht mehr.
page-changed = Die Seite wurde inzwischen außerhalb geändert.
page-full =
    { $named ->
        [no] Die Seite ohne Namen ist voll, mehr als { $most } Tasten passen nicht.
       *[yes] Die Seite „{ $name }“ ist voll, mehr als { $most } Tasten passen nicht.
    }
page-last = Die letzte Seite bleibt immer übrig.
name-missing = Der Name darf nicht leer sein.
name-too-long = Der Name ist zu lang, erlaubt sind höchstens { $most } Zeichen.

### The settings window: what a key does

action-kind = Art der Aktion
action-program = Programm
action-workspace = Workspace
action-command = Befehl
program-search = Programm suchen
program-list = Installierte Programme
program-terminal = Öffnet ein Terminal
program-in-terminal = { $description } · im Terminal
program-none = Kein Programm gefunden
program-none-hint = Ein eigenes Skript kannst du links unter „Befehl“ eintragen.
program-not-installed = „{ $name }“ ist nicht installiert.
program-not-found = Das Deck findet „{ $program }“ nicht. Nimm den vollen Pfad: { $path }
program-takes-nothing = „{ $name }“ nimmt keine zusätzlichen Angaben an.
program-takes-nothing-advice = Lösche sie oder trage das Programm zusammen mit ihnen als Befehl ein.
program-takes-no-option = „{ $name }“ hält „{ $option }“ für eine Datei.
program-takes-no-option-advice = Für Schalter trage das Programm als Befehl ein, etwa „firefox --private-window“.
program-missing-advice = Wähle etwas anderes oder lösche die Taste.
workspace-number = Workspace { $number }
workspace-which = Zu welchem Workspace?
workspace-other = Ein anderer
workspace-field = Nummer oder Name
workspace-empty = Der Name ist leer.
command-which = Welcher Befehl?
command-example = Hallo Welt
command-hint = Der Befehl startet direkt, ohne Shell: Anführungszeichen halten Wörter zusammen, aber $HOME, | und > haben keine Wirkung.
command-secrets = Schreibe keine Passwörter oder Tokens hinein: Schlägt der Befehl fehl, kann seine Ausgabe im Protokoll stehen.
command-open-quote = Das Anführungszeichen { $quote } wird nicht geschlossen.
command-open-escape = Nach dem letzten \ fehlt ein Zeichen.
offer-hide = Deck ausblenden
offer-hide-hint = Ein Pfeil am unteren Rand holt es zurück
offer-settings = Einstellungen
offer-settings-hint = Öffnet dieses Fenster
offer-control = Kontrollzentrum
offer-control-hint = Schnelle Einstellungen öffnen oder schließen
offer-notifications = Benachrichtigungen
offer-notifications-label = Mitteilungen
offer-notifications-hint = Im Kontrollzentrum öffnen oder schließen
offer-launcher = App-Starter
offer-launcher-hint = Programme suchen und starten
offer-clipboard = Zwischenablage
offer-clipboard-hint = Verlauf öffnen oder schließen
offer-region = Screenshot Bereich
offer-region-label = Bereich
offer-region-hint = Einen Ausschnitt aufziehen
offer-screen = Screenshot Vollbild
offer-screen-label = Vollbild
offer-screen-hint = Der ganze Bildschirm
offer-color = Farbpipette
offer-color-label = Pipette
offer-color-hint = Eine Farbe vom Bildschirm kopieren
offer-awake = Wachhalten
offer-awake-hint = Bildschirm nicht abschalten, an oder aus
offer-lock = Sperren
offer-lock-hint = Den Bildschirm sofort sperren
offer-session = Sitzungsmenü
offer-session-hint = Abmelden, neu starten, herunterfahren

### The settings window: the icon of a key

icon-choose = Symbol wählen
icon-search = Symbol suchen
icon-plain = Einfarbig
icon-programs = Programme
icon-list = Symbole
icon-none = Kein Symbol gefunden
icon-none-hint = Die Namen sind englisch, zum Beispiel „camera“, „folder“ oder „audio“.
icon-characters = Ein oder zwei Zeichen
icon-or-characters = Oder ein bis zwei Zeichen:
icon-characters-missing = Gib ein oder zwei Zeichen ein.
icon-characters-too-many = Mehr als zwei Zeichen passen nicht.

### The settings window: Home Assistant

devices-on-deck = Auf dem Deck
devices-on-deck-list = Geräte auf dem Deck
devices-none =
    Noch keine Geräte.
    Wähle rechts aus, was das Deck zeigen soll.
devices-hint = Alt+Pfeile: verschieben   Alt+Pos1: ganz nach oben   Entf: entfernen
devices-count =
    { $count ->
        [one] { $count } Gerät
       *[other] { $count } Geräte
    }
devices-found = { $count } von { $all }
devices-swipe = Ab hier per Wischen
devices-pair = Diese beiden teilen sich auf dem Deck eine Zeile
devices-available = Verfügbar
devices-available-list = Verfügbare Geräte
devices-reload = Neu laden
devices-search = Geräte suchen
devices-search-hint = Name, Raum oder ID
devices-all = Alle
devices-nothing = Nichts gefunden
devices-nothing-hint = Kein Gerät passt zur Suche und zu den Filtern.
devices-loading = Geräte werden geladen …
devices-incomplete = Home Assistant gibt diesem Benutzer nicht alle Angaben heraus. Räume können fehlen und ausgeblendete Geräte in der Liste stehen.
devices-not-loaded = Geräte nicht geladen
devices-not-requested = Der Abruf startet nicht: { $error }.
devices-not-set-up = Verbinde das Deck mit Home Assistant, dann stehen hier deine Geräte.
devices-set-up = Verbindung einrichten
devices-rejected-title = Anmeldung abgelehnt
devices-rejected = Home Assistant nimmt das gespeicherte Token nicht mehr an. Melde das Deck neu an.
devices-unavailable = Deine gewählten Geräte kannst du trotzdem umbenennen, sortieren und entfernen.
device-area = Raum
device-all-areas = Alle Räume
device-no-area = Kein Raum
device-hidden = { $area } · in Home Assistant ausgeblendet
device-inactive = { $area } · in Home Assistant nicht aktiv
device-missing = In Home Assistant nicht gefunden
device-other-name = { $detail } · auf dem Deck „{ $name }“
device-label = { $name }, { $kind }, { $detail }
device-label-chosen = { $name }, { $kind }, { $detail }, ist auf dem Deck
kind-light = Licht
kind-climate = Klima
kind-sensor = Sensor
device-drag = Ziehen oder Alt+Pfeiltasten
device-name = Name auf dem Deck
device-remove = Vom Deck entfernen
device-remove-hint = Vom Deck entfernen (Entf)
device-gone = Dieses Gerät ist nicht mehr auf dem Deck.
device-there = Dieses Gerät ist schon auf dem Deck.

### The settings window: connections

link-online = Verbunden
link-connecting = Verbinde …
link-connecting-hint = Bei Discord kann das eine halbe Minute dauern.
link-offline = Nicht erreichbar
link-offline-hint = Läuft { $service }? Das Deck versucht es weiter.
link-offline-hint-address = Läuft { $service } unter { $address }? Das Deck versucht es weiter.
link-expired = Anmeldung abgelaufen
link-expired-hint = { $service } nimmt den bisherigen Zugang nicht mehr an.
link-other-address = Anmeldung für eine andere Adresse
link-other-address-hint = In der Konfiguration steht jetzt { $address }. Melde dich nur neu an, wenn das dein Home Assistant ist.
link-new = Noch nicht eingerichtet
link-new-discord = Damit das Deck Mikro und Ton in Discord zeigen und schalten kann.
link-new-home = Damit das Deck Lichter, Klima und Sensoren zeigen kann.
link-checking = Wird geprüft …
link-no-deck = Deck läuft nicht
link-unknown = Zustand unbekannt
link-unknown-hint = Starte das Deck neu, dann erscheint der Zustand hier.
link-renew = Erneut anmelden
link-sign-in-again = Neu anmelden
link-set-up = Einrichten
deck-start = Deck starten
deck-restart = Deck neu starten
deck-starting = Das Deck startet.
deck-not-starting = Das Deck startet nicht
deck-not-installed = Das Deck ist nicht installiert
deck-not-installed-hint = Damit das Deck von selbst startet, muss es als Dienst eingerichtet sein. Führe dazu im Ordner mit dem Quelltext von LedgeDeck ./install.sh aus.
deck-log = Protokoll
deck-log-show = Protokoll anzeigen
deck-log-label = Protokoll des Decks
deck-log-copied = Protokoll kopiert
deck-log-empty = Das Protokoll ist leer
deck-log-empty-hint = Hier steht, was das Deck meldet, wenn es als Dienst läuft.
deck-log-unreadable = Das Protokoll lässt sich nicht lesen
tool-not-starting = { $name } startet nicht: { $error }
tool-silent = { $name } antwortet nicht.
tool-silent-because = { $name } antwortet nicht: { $error }
tool-failed = { $name } ist fehlgeschlagen.
tool-says = { $name } meldet: { $line }
deck-unknown = Der Zustand des Decks ist unbekannt: { $error }
deck-tells-nothing = { $owner } sagt nicht, wie das Deck verbunden ist: { $error }

### The settings window: signing in

login-moment = Einen Moment …
login-id-hint = Die lange Zahl unter „General Information“ in deiner Discord-App.
login-token-hint = Bleibt unsichtbar und kommt nur in den Schlüsselbund.
login-open-page = Im Browser öffnen
login-no-browser = Es gibt keinen Browser für diese Seite.
login-copy = { $text } kopieren
login-failed = Das hat nicht geklappt
login-failed-because = Nicht angemeldet. { $reason }
login-not-starting = Die Anmeldung startet nicht: { $error }.
login-page-not-opened = Die Seite lässt sich nicht öffnen: { $error }
