# Texts and languages

Everything that people read is in `en/ledgedeck.ftl` and `de/ledgedeck.ftl`. Both
are [Fluent](https://projectfluent.org/fluent/guide/) files and part of the
program, so nothing has to be installed with it.

The language follows the system: `LC_ALL`, `LC_MESSAGES`, `LANG`, in this order,
and `LANGUAGE` as a list of preferences before them. German systems get German,
all others get English. To try the other one: `LANGUAGE= LC_ALL=en_US.UTF-8 ledgedeck --help`.

## Changing a text

In the code a text is `fl!("name")`, or `fl!("name", device = value)` if something
is inserted. The name and the arguments are checked against the English file when
the program is built. `cargo test --test i18n` checks everything else, such as
that both files have the same texts and arguments in the same order.

- One message is a whole sentence. Never put a sentence together from parts: the
  order of the parts is different in every language. If something varies, write one
  message for each case or let the message choose (`{ $mic -> [muted] … *[on] … }`).
- For numbers let the message choose between singular and plural:
  `{ $count -> [one] { $count } device *[other] { $count } devices }`.
- Values are inserted as they are. A device may be called `{x}`.
- Texts on the deck are short, because its tiles are small. Compare with the length
  of the English and the German one, and look at the result.
- A name in quotes may be missing. Such messages have two texts and choose by
  `$named`; in the code that is `named!("name", value)`.
- What the settings write into the configuration, such as the name of a new page, is
  in the language of that moment and stays as it is.
- What a command is called and what is in the configuration file (`launch`,
  `entities`) is the same in every language.

## Adding a language

1. Copy `en/ledgedeck.ftl` to a directory with the code of the language, for example
   `fr/ledgedeck.ftl`, and translate what is behind the `=`. The comments say where a
   text appears if that is not obvious.
2. Add the language to `Language`, `known` and `loader` in `src/i18n.rs`, and say in
   `written` and `percent` how it writes numbers.
3. The compiler and `tests/i18n.rs` show what else has to know about it.
4. Some texts are needed without the program or before it. They are not in the `.ftl`
   files: the first configuration in `data/config.default.en.toml`, the messages of
   `install.sh` in the table at its top, and the entry for the launcher in
   `data/*.desktop`. Tests compare the languages there as well.

## Tone

Short, friendly and for people who are not developers. Say what has happened and
what helps, and use the same word for the same thing every time. Sentence case
(“Open file”, not “Open File”), American spelling, quotes “like this” in
English and „so“ in German, and … for something that is still
going on, in German with a space before it. English writes “45%”, German „45 %“.
German says „du“.

Steps in Discord and Home Assistant use exactly the words that are on the screen
there, in the language of the guide.

## Glossary

| German | English | |
|---|---|---|
| Deck | deck | the program on the Xeneon Edge |
| Taste | key | on a page of the deck |
| Seite | page | |
| Kachel | tile | everything on the deck that has a frame of its own |
| Halten | hold | a key that has to be held |
| Symbol | icon | of a key |
| Beschriftung | label | of a key |
| Einstellungen | settings | the window; “Settings” as a title |
| Verbindungen | connections | |
| Zustand | status | of a connection or of the deck; a device has a state |
| Protokoll | log | “Deck log” |
| Konfiguration | configuration | the file `config.toml` |
| Eintrag, Abschnitt | entry, section | in that file |
| Fassung | version | of that file |
| Außerhalb geändert | Changed elsewhere | by another program |
| Sicherung | backup | |
| Ungültige Eingabe | invalid text | what somebody has typed |
| Rückgängig, Wiederholen | undo, redo | |
| Entfernen, Löschen | remove, delete | remove from a list, delete for good |
| Abbrechen, abgebrochen | cancel, canceled | |
| Erneut versuchen | try again | |
| Discord-Mikro | Discord mic | “microphone” in a sentence |
| Discord-Ton | Discord sound | |
| Stumm | Muted | Discord calls it “Mute” |
| Ton aus | Off | on the tile “Discord sound”. Discord calls it “Deafen”; use “deafened” only for a person |
| Schaltet … | Switching… | |
| Nicht bestätigt | Not confirmed | |
| Verbinde … | Connecting… | |
| Verbunden | Connected | |
| Nicht verbunden | Not connected | |
| Nicht erreichbar | Unavailable | on a tile, as in Home Assistant; “cannot be reached” in a sentence |
| Anmeldung | login | the thing |
| anmelden | sign in | what the deck does; “log in” for what people do on a website |
| Neu anmelden | Sign in | “Sign in again” only after a login has expired or was rejected |
| andere Adresse | different address | than the one the login was made for |
| Erneut anmelden | Renew login | the button beside a login that works |
| Einrichten | Set up | the button before the first login |
| Zugang | access, login | |
| Token | token | “long-lived access token” in Home Assistant |
| Schlüsselbund | keyring | |
| Autorisieren | Authorize | the button in Discord |
| Weiterleitung | redirect | in Discord's developer portal |
| Gerät | device | also for what Home Assistant calls an entity |
| Entity-ID | Entity ID | |
| Bereich, Raum | area | in Home Assistant |
| Bereich | section | of the settings window |
| Licht, Klima, Sensor | light, climate, sensor | “climate devices” for more than one |
| Personen, Sicherheit | People, Security | in Home Assistant |
| Zuhause, Unterwegs | Home, Away | |
| Lautstärke | volume | |
| Keine Wiedergabe | Nothing playing | |
| Hintergrunddienst | background service | |
| Oberfläche | interface | |
| App-Starter | Launcher | of the desktop |
| Screenshot Bereich, Vollbild | Region screenshot, Fullscreen screenshot | the keys say “Region” and “Full screen” |
| Workspace | workspace | |
| Programm | program | in a sentence as well; not “app”, which is the one in Discord |
| Befehl | command | typed by the user |
| Zusätzliche Angaben | launch options | what a program gets besides its name |
| Schalter | option | one that begins with a dash, such as `--private-window` |
| ohne Namen | unnamed | “Unnamed key added” |
| Halten nötig | Hold to activate | the switch for a key |
| lässt sich nicht starten | could not be started | |
| Verdoppeln | duplicate | |
| Übernehmen | Apply | |
| Zurück, Weiter, Schließen | Back, Continue, Close | |
| Ab hier per Wischen | Swipe to see the rest | |
| Strg, Umschalt, Entf, Pfeile | Ctrl, Shift, Delete, Arrows | |
| Bild auf, Bild ab, Pos1, Ende | Page Up, Page Down, Home, End | |
