# The English texts. The program is checked against this file when it is built,
# and it is what everybody sees whose language has no file of its own.
# See ../README.md for the glossary and for how to add a language.

### The command line

cli-about = Touch deck for the Xeneon Edge. Starts the deck if no command is given
cli-toggle = Hide the running deck, or show it again
cli-settings = Open the settings window
cli-setup = Set up the login for a service
cli-setup-discord = Connect the deck to Discord, step by step
cli-setup-home-assistant = Connect the deck to Home Assistant, step by step
cli-ha = Show what is available in Home Assistant
cli-ha-list = List lights, climate devices and sensors without switching anything
cli-help-command = Show this help or the help for a command
cli-help-option = Show this help
cli-version-option = Show the version
# Stands before the command, such as “Usage: ledgedeck setup <COMMAND>”.
cli-usage = Usage:
cli-commands = Commands
cli-options = Options
# Stands for any command, such as in “ledgedeck setup <COMMAND>”.
cli-command-name = COMMAND
cli-error-unknown-command = There is no command “{ $command }”.
cli-error-unknown-argument = “{ $argument }” does not belong here.
cli-error-extra-value = “{ $option }” does not take a value, but “{ $value }” was given.
cli-error-other = LedgeDeck cannot be started like this.
cli-error-similar = Did you mean “{ $suggestion }”?
cli-error-help = Use “--help” to see what you can do.

### The program itself

error = Error: { $reason }
core-dumps-stay-on = Core dumps cannot be turned off: { $error }
already-running = LedgeDeck is already running. The deck is now visible.
not-running = LedgeDeck is not running.
no-answer-from-deck = LedgeDeck does not respond
no-state-directory = Neither XDG_STATE_HOME nor HOME is set
no-config-directory = Neither XDG_CONFIG_HOME nor HOME is set
variable-not-set = { $name } is not set
login-used-now = The running deck is now reconnecting.
login-used-later = The deck is not running at the moment. It will connect the next time it starts.
login-not-passed-on = The running deck could not be reached ({ $error }). Please restart it once.
no-display = No display: the deck needs a Wayland session
no-display-connection = No connection to the display
no-layers = The compositor does not support layers (wlr-layer-shell)
no-session-bus = No connection to the session bus
session-bus-silent = The session bus does not respond
session-bus-unclear = The session bus gave an unexpected answer
backend-not-starting = The background service could not be started
backend-stopped = The background service is no longer running
backend-silent = The background service does not respond, so what the deck shows is no longer valid
backend-given-up = The background service has not responded for over 30 seconds. The deck is closing so that the service can restart it
interface-given-up = The interface has not responded for over 30 seconds. The deck is closing so that the service can restart it
timed-out = Timed out

### On the deck: states that several tiles have
### These have to be short. The longest one that fits is about “Not confirmed”.

state-on = On
state-off = Off
state-open = Open
state-closed = Closed
state-home = Home
state-not-home = Away
state-unavailable = Unavailable

### On the deck: Discord
### “Muted” is Discord's own word. Discord calls the other one “deafened”, but a sound
### is just off.

discord-mic = Discord mic
discord-sound = Discord sound
discord-mic-on = On
discord-mic-muted = Muted
discord-sound-on = On
discord-sound-deafened = Off
discord-connecting = Connecting…
discord-not-connected = Not connected
discord-sign-in = Sign in
discord-switching = Switching…
discord-unconfirmed = Not confirmed
# What to do, on a tile that is waiting for a login or for the setup. Nobody knows
# here whether there has been a login before.
open-settings = Open the settings
or-setup-discord = or: ledgedeck setup discord

### On the deck: media and volume

media-nothing = Nothing playing
media-playing = Playing
media-paused = Paused
# Has the room of about nine letters.
volume-no-device = No device
volume-muted = Muted

### On the deck: Home Assistant

home-set-up = Set up Home Assistant
home-no-devices = No devices selected
home-sign-in = Sign in: open the settings
home-connecting = Connecting to Home Assistant…
home-unavailable = Home Assistant unavailable
# The new target temperature is on its way.
climate-setting = Adjusting…
or-setup-home-assistant = or: ledgedeck setup home-assistant
or-ha-list = or: ledgedeck ha list

### On the deck: keys and pages

key-failed = Failed
config-notice = Configuration error – { $error }

### The log of the interface

config-invalid-log = Invalid configuration: { $error }
edge-waiting = Xeneon Edge not connected, the deck is waiting for it
edge-found = Xeneon Edge found
edge-removed = Xeneon Edge removed
theme-not-watched = Changes to the color scheme will not be noticed: { $error }
symbol-too-slow = The icon { $path } is too complex

### Keys and what they start

action-failed = Action failed: { $error }
key-too-late = Key press ignored because it arrived too late
command-empty = The command is empty
hyprctl-silent = hyprctl does not respond
hyprctl-not-starting = hyprctl could not be started
workspace-not-switched = Workspace not switched, hyprctl ({ $status }): { $output } { $errors }
program-not-starting = { $name } could not be started
program-without-stderr = stderr is missing
program-output-not-taken = The output of { $name } is not being read: { $error }
program-lost = Lost track of { $name }
program-lost-because = Lost track of { $name }: { $error }
program-failed = { $name } ended with an error ({ $status }): { $output }
program-ended = { $name } ended ({ $status })

### Hyprland

monitor-not-restored = Active monitor not restored: { $error }
monitor-still-active = The deck's monitor is still active
hyprland-silent = Hyprland does not respond
hyprland-given-up = Gave up after { $milliseconds } ms
hyprland-unexpected = Unexpected answer from Hyprland
hyprland-says = Hyprland says: { $error }
hyprland-unavailable = Hyprland cannot be reached

### Sound and media

audio-lost = Connection to the audio server lost
audio-no-volume = The volume cannot be shown: { $error }
audio-no-mainloop = no main loop
audio-no-context = no context
audio-unavailable = The audio server cannot be reached
media-bus-lost = Connection to the session bus lost
media-not-shown = Media cannot be shown: { $error }
media-no-players = The list of media players is not available: { $error }
media-key-too-late = Media key ignored because it arrived too late
media-call-failed = { $player }: { $method } failed: { $error }
media-player-silent = { $player } does not respond: { $error }

### The keyring

keyring-unavailable = The keyring cannot be reached
keyring-no-default = There is no default keyring
keyring-locked = The keyring is locked
keyring-not-unlocked = The keyring was not unlocked
keyring-silent = The keyring does not respond
keyring-no-search = The keyring cannot be searched
keyring-keeps-entry = The keyring did not return the entry
keyring-not-text = The entry in the keyring is not text
keyring-refuses-entry = The keyring does not accept the entry
keyring-not-deleted = The entry could not be deleted from the keyring

### The configuration file: what is wrong with it

config-line = Line { $line }: { $reason }
config-not-text = The file is not UTF-8 text.
config-unreadable = The file cannot be read: { $error }
config-not-created = { $path } cannot be created
config-is-invalid = The configuration is not valid
config-duplicate = An entry or section appears twice.
config-not-toml = This is not valid TOML. Check quotes, brackets, commas and “=”.
config-page-no-section = A page has to be a section with entries.
config-key-no-section = A key has to be a section with entries.
config-field-no-section = “{ $field }” has to be a section with entries.
# The names of the entries are the same in every language.
config-unknown-entry = Unknown entry “{ $entry }”. Allowed: { $allowed }.
config-missing-entry = The entry “{ $field }” is missing.
config-no-list = “{ $field }” has to be a list.
config-no-text = “{ $field }” expects text in quotes.
config-no-page = The file does not contain any pages ([[page]]).
config-too-many-keys = The page “{ $page }” has { $count } keys, but { $most } is the maximum.
config-hold = “hold” expects true or false.
config-workspace-empty = The name of the workspace is empty.
config-unknown-action = Unknown action “{ $action }”. Allowed: launch, run, workspace, hide-deck, settings.
config-command-empty = The command is empty.
config-lists-and-entities = “{ $list }” and “entities” cannot be used together. List all devices under “entities”.
config-id-not-shown = The deck cannot show “{ $id }”: an ID starts with “climate.”, “light.” or “sensor.”.
config-id-twice = “{ $id }” appears twice in “entities”.
config-id-wrong-list = “{ $id }” does not belong in { $list }: only IDs that start with “{ $domain }.” go there.
config-id-without-quotes = The ID has to be in quotes, for example "light.living_room" = "Ceiling light".
config-names-waiting = Names in [home.names] whose device is not selected: { $ids }
config-name-empty = The name for “{ $id }” is empty.
config-name-too-long = The name for “{ $id }” is too long. It can have up to { $most } characters.

### The configuration file: changing and watching it

config-changed = The configuration has been changed in the meantime.
config-no-access = The configuration cannot be read or written: { $error }
config-change-invalid = A change does not fit into the configuration: { $error }
config-path-unreadable = { $path } cannot be read
config-change-impossible = The change cannot be saved.
config-change-lost-pages = The change cannot be saved (pages).
config-change-lost-discord = The change cannot be saved (Discord).
config-change-lost-home = The change cannot be saved (Home Assistant).
config-changes-unseen = Changes to the configuration will not be noticed: { $error }
config-path-without-name = The path of the configuration has no file name
config-watch-error = Error while watching the configuration: { $error }
config-not-watched = { $path } cannot be watched

### Two changes to the same configuration: here, and in the file

merge-device-gone = The device “{ $name }” is no longer in the file.
merge-device-deleted = The device “{ $name }” was changed in the file and deleted here.
merge-page-gone = The page “{ $name }” is no longer in the file.
merge-page-deleted = The page “{ $name }” was changed in the file and deleted here.
merge-key-gone = The key “{ $name }” is no longer in the file.
merge-key-deleted = The key “{ $name }” was changed in the file and deleted here.
merge-key-changed-twice = The key “{ $name }” was changed both here and in the file.

### Signing in, in the terminal and in the settings
### The questions of the terminal: the answer is typed behind them.

login-aborted = Canceled, nothing was changed.
login-question-default = { $name } (press Enter for { $default }):
login-question = { $name }:
login-question-hidden = { $name } (will not be shown; paste it and press Enter):
login-no-hidden-input = The terminal does not allow hidden input
login-old-not-restored =
    { $error }

    Also, the previous login could not be put back into the keyring. Once the problem is fixed, please sign in again. { $second }
login-new-not-removed =
    { $error }

    Also, the new login could not be removed from the keyring again. Once the problem is fixed, please sign in again. { $second }
login-directory-not-opened = { $path } cannot be opened
login-other-is-stored = Another login is being saved right now. Please try again.
login-config-invalid = The configuration { $path } contains an error. Please fix it first. { $error }

### Signing in to Discord
### The guides are wrapped at about 85 letters and numbered. The settings window
### takes the paragraphs, steps and points apart, so their form has to stay: a
### title, empty lines, steps as “  1. ”, points as “  - ”, both indented.
### What is in quotes is called like this in Discord and its developer portal.

discord-guide =
    Connect LedgeDeck to Discord

    Discord can only be controlled through a small “app” of your own. You create it
    once, which takes about two minutes. If you already have one, go straight to step 7.

      1. Open https://discord.com/developers/applications in your browser and log in.
      2. Click “New Application”, enter a name such as LedgeDeck and confirm with
         “Create”.
      3. Click “OAuth2” on the left.
      4. Under “Redirects”, click “Add Redirect” and enter exactly this:
         http://127.0.0.1
      5. Turn on “Public Client”.
      6. Click “Save Changes” at the bottom. Signing in does not work without saving.
      7. Click “General Information” on the left and copy the “Application ID”.

    You do not need the “Client Secret”. Do not enter it anywhere.
discord-id-name = Application ID
discord-id-digits = The Application ID consists of digits only.
discord-wait-connection =
    Connecting to Discord. This can take half a minute, because Discord limits new
    connections. Please wait.
discord-wait-consent =
    Now switch to Discord. A window there asks whether your app may have access.
    Click “Authorize”. You have two minutes to do so.
discord-wait-login = Access granted. Finishing the login…
discord-done =
    Done. Current state in Discord – microphone: { $mic ->
        [muted] muted
       *[on] on
    }, sound: { $sound ->
        [deafened] off
       *[on] on
    }.
discord-no-random = The system does not provide random numbers
discord-refused-terminal = { $error }. Did you click “Cancel” in the window? If so, just start `ledgedeck setup discord` again.
discord-refused-window = { $error }. Did you click “Cancel” in the window? If so, just try again.
discord-rejected = Discord rejected the login. Check under “OAuth2” in your app that “Public Client” is turned on and saved, and try again.
discord-try-later = { $reason }. Please try again later.
discord-try-again = { $error }. Please try again.
discord-start-first = Discord is not running. Start Discord, log in there and try again.
discord-blocked =
    Discord does not respond. There are two common reasons:
      - Discord limits new connections. Wait a minute and try again.
      - A window that asks for access is still open there, sometimes behind other
        windows. Close it and try again.
    If neither helps, quit Discord completely (right-click its icon in the system tray,
    “Quit Discord”) and start it again.
discord-redirect-missing =
    The redirect is missing from your Discord app. This is how to fix it:
      1. Open https://discord.com/developers/applications and click your app.
      2. Click “OAuth2” on the left.
      3. Under “Redirects” it has to say exactly http://127.0.0.1, without a slash at the end.
      4. Click “Save Changes” at the bottom.
discord-redirect-again-terminal = Then start `ledgedeck setup discord` again.
discord-redirect-again-window = Then try again.
discord-unknown-id = Discord does not know this Application ID. Copy it again from “General Information”; it consists of digits only.

### The connection to Discord: errors and log

discord-not-running = Discord is not running
discord-takes-nobody = Discord is not accepting connections at the moment. It limits new connections, or a window is still open there
discord-silent = Discord does not respond
discord-closed-code = Discord closed the connection (code { $code })
discord-closed = Discord closed the connection
discord-refuses-code = Discord refused a request (code { $code })
discord-refuses = Discord refused a request
discord-disturbed = There is a problem with the connection to Discord ({ $kind })
discord-too-long = Discord sent a message that is too large
discord-unreadable = Discord sent a message that cannot be read
discord-service-status = Discord's login service responded with { $status }
discord-service-unclear = Discord's login service gave an unexpected answer
discord-service-unavailable = Discord's login service cannot be reached: { $error }
discord-not-signed-in = The deck is not signed in to Discord. Open the settings or run `ledgedeck setup discord` to sign in
discord-login-expired = Access to Discord has expired or been revoked. Please sign in again in the settings or with `ledgedeck setup discord`
discord-login-refused = Discord does not accept the renewed login either: { $error }. Please sign in again in the settings or with `ledgedeck setup discord`
discord-old-login-holds = { $reason }. The previous login is still valid
discord-renewed-login-fails = Could not sign in, even with the renewed login: { $error }
discord-old-login-fails = Could not sign in with the previous login: { $error }
discord-no-access-to-login = The login for Discord cannot be read or saved: { $error }
discord-log-offline = Discord: not connected
discord-log-connecting = Discord: connecting
discord-log-online = Discord: connected
discord-log-needs-login = Discord: login needed
discord-log-connected = Connected to Discord
discord-tap-too-late = Tap ignored because it arrived too late
discord-tap-outdated = Tap ignored because the state has just changed
discord-mute-restored = The microphone was muted before and is being muted again
discord-mute-protected = The microphone opened after connecting and is being muted again
discord-change-unconfirmed = Discord has not confirmed the change
# Why the deck has asked Discord for a change.
discord-sent-restoration = To Discord: restoring the previous state
discord-sent-affirmation = To Discord: repeating the current state
discord-sent-tap = To Discord: tap
discord-sent-protection = To Discord: protection after connecting
discord-mic-not-saved = State of the microphone not saved: { $error }

### Signing in to Home Assistant
### What is in quotes is called like this in Home Assistant.

hass-guide =
    Connect LedgeDeck to Home Assistant

    The deck needs a “long-lived access token”. This is a kind of password that is only
    for the deck and that you can delete in Home Assistant at any time.

    It is best to first create a separate user without administrator rights under
    “Settings”, “People”, and log in as that user in your browser.

      1. Open Home Assistant in your browser.
      2. Click your profile picture at the bottom left.
      3. Click “Security” at the top.
      4. At the very bottom, under “Long-lived access tokens”, click “Create token” and
         enter a name such as LedgeDeck.
      5. Copy the token right away, it is only shown this once.

    With http://, all data travels through your home network unencrypted, even the token.
hass-address-name = Address
# The terminal asks for the address like this, the window shows the hint below it.
hass-address-question = Address, the first part of what your browser shows (for example http://192.168.1.20:8123):
hass-address-hint = The first part of the address in your browser, for example http://192.168.1.20:8123.
hass-address-form = The address has to start with http:// or https://, for example http://192.168.1.20:8123.
# Below the hint in the window, which has the example already.
hass-address-form-brief = The address has to start with http:// or https://.
hass-address-with-login = The address must not contain a user name or password. The token belongs in the keyring: use the settings or `ledgedeck setup home-assistant` to sign in.
hass-token-name = Token
# The question for the token, once there is an address.
hass-token-name-for = Token for { $address }
hass-token-incomplete = This is not a complete token. It is one long line without spaces.
hass-wait-login = Checking the login…
hass-done = Done. The deck can sign in to Home Assistant { $version }.
hass-next-terminal = `ledgedeck ha list` shows which devices you can add to the configuration.
hass-next-window = Under “Home Assistant” you choose which devices the deck shows.
hass-check-connection = Home Assistant cannot be reached. Check that it is running, that this computer is on the same network and that the address is right, including the number after the colon (usually 8123).
hass-check-address = { $error }. Enter the address as it appears in the browser, but only up to the first “/” after the name.
hass-token-rejected-terminal = Home Assistant rejected the token. Create a new one, copy all of it and start `ledgedeck setup home-assistant` again.
hass-token-rejected-window = Home Assistant rejected the token. Create a new one, copy all of it and try again with that.
hass-check-encryption = { $error }. Either the address starts with http:// instead of https://, or this computer does not trust the certificate.
hass-try-again = { $error }. Please try again.

### The connection to Home Assistant: errors and log

hass-unavailable = Home Assistant cannot be reached ({ $kind })
hass-somebody-else = What answers at this address is not Home Assistant
hass-somebody-else-status = What answers at this address is not Home Assistant (HTTP { $status })
hass-no-encryption = The encrypted connection to Home Assistant cannot be established
hass-rejects-token = Home Assistant rejects the token
hass-silent = Home Assistant does not respond
hass-closed = Home Assistant closed the connection
hass-disturbed = There is a problem with the connection to Home Assistant ({ $kind })
hass-too-long = Home Assistant sent a message that is too large
hass-unreadable = Home Assistant sent a message that cannot be read
hass-refuses = Home Assistant refused a request ({ $refusal })
hass-log-connected = Connected to Home Assistant
hass-log-token-rejected = Home Assistant rejects the token. Please sign in again in the settings or with `ledgedeck setup home-assistant`
hass-log-token-missing = The token for Home Assistant is missing. Open the settings or run `ledgedeck setup home-assistant` to sign in
hass-log-other-address = The saved token for Home Assistant belongs to a different address and is therefore not sent to { $address }. If that is your Home Assistant, please sign in again in the settings or with `ledgedeck setup home-assistant`
hass-command-too-late = Command ignored because it arrived too late
hass-not-switched = Home Assistant did not switch { $id } ({ $refusal })
hass-tap-outdated = { $id } changed before it was switched, so the tap is ignored

### ledgedeck ha list

list-lights = Lights
list-climate = Climate
list-sensors = Sensors
list-id = Entity ID
list-name = Name
list-area = Area
list-empty = Home Assistant has no lights, climate devices or sensors.
list-incomplete =
    Note: Home Assistant does not share all details with this user. Areas may be missing,
    and hidden devices may appear in the list as well.
list-not-set-up = Home Assistant is not set up yet. Please run `ledgedeck setup home-assistant` first.
list-other-address = The login for Home Assistant belongs to a different address. The configuration now says { $address }. Only run `ledgedeck setup home-assistant` to sign in again if that is your Home Assistant.

### The settings window: the frame

window-title = LedgeDeck – Settings
section-keys = Keys
section-connections = Connections
# What stands behind the colon is one of the steps below.
undo = Undo (Ctrl+Z)
undo-step = Undo: { $step } (Ctrl+Z)
redo = Redo (Ctrl+Shift+Z)
redo-step = Redo: { $step } (Ctrl+Shift+Z)
# A button beside what has just been done.
undo-button = Undo
try-again = Try again
button-back = Back
button-continue = Continue
button-close = Close
button-copy = Copy
button-apply = Apply
button-delete = Delete
settings-need-display = No display: the settings need a graphical session
settings-no-style = The style of libadwaita is missing, so your own gtk.css applies here as well

### The settings window: steps that can be undone

# They also stand on their own, in a message right after the step. “named” says
# whether there is a name.
step-typing = Typing
step-several = Recent changes
step-key-added =
    { $named ->
        [no] Unnamed key added
       *[yes] Key “{ $name }” added
    }
step-key-changed =
    { $named ->
        [no] Unnamed key changed
       *[yes] Key “{ $name }” changed
    }
step-key-icon =
    { $named ->
        [no] Icon of unnamed key changed
       *[yes] Icon of key “{ $name }” changed
    }
step-key-duplicated =
    { $named ->
        [no] Unnamed key duplicated
       *[yes] Key “{ $name }” duplicated
    }
step-key-moved =
    { $named ->
        [no] Unnamed key moved
       *[yes] Key “{ $name }” moved
    }
step-key-deleted =
    { $named ->
        [no] Unnamed key deleted
       *[yes] Key “{ $name }” deleted
    }
step-key-renamed = Key renamed
step-key-arguments = Launch options changed
step-key-hold = “Hold to activate” turned on
step-key-tap = “Hold to activate” turned off
step-page-added = Page added
step-page-renamed = Page renamed
step-page-moved =
    { $named ->
        [no] Unnamed page moved
       *[yes] Page “{ $name }” moved
    }
step-page-deleted =
    { $named ->
        [no] Unnamed page deleted
       *[yes] Page “{ $name }” deleted
    }
step-device-added =
    { $named ->
        [no] Unnamed device added
       *[yes] Device “{ $name }” added
    }
step-device-renamed = Device renamed
step-device-moved =
    { $named ->
        [no] Unnamed device moved
       *[yes] Device “{ $name }” moved
    }
step-device-removed =
    { $named ->
        [no] Unnamed device removed
       *[yes] Device “{ $name }” removed
    }

### The settings window: the configuration file

file-broken-title = The configuration contains an error
file-broken = The file contains an error. { $error }
file-conflict-title = The file was changed elsewhere
file-conflict = Your last change here is not saved yet. Which version do you want?
file-undecided = The file was changed elsewhere, and you have not decided yet which version to keep.
file-mine-invalid = Your version can no longer be used: { $reason }
file-gone-title = The file no longer exists
file-gone = The file no longer exists.
file-gone-advice = You can create it again from the settings in this window. Comments you wrote in the file may be lost.
file-gone-now = The file is not there right now. Wait a moment and try again.
file-still-broken = The file has just been changed, but it still contains an error.
file-not-saved = Not saved
file-slow = Saving is taking unusually long.
file-locked = Nothing can be changed right now.
file-read-only = The file or its folder is read-only.
file-disk-full = There is no space left on the disk.
file-no-program = No program is set up to open this file.
# The buttons for all this. Up to two of them stand beside the text.
file-open = Open file
file-restore = Restore backup
file-create = Create file again
file-keep-theirs = Version in the file
file-keep-mine = My version
# Short messages at the bottom of the window. They have to fit into the smallest one.
file-reloaded = The file was changed elsewhere and has been reloaded.
file-reloaded-steps = The file was changed elsewhere. Earlier changes can no longer be undone.
file-reloaded-input = The file has been reloaded and invalid text discarded.
file-restored = Backup restored. The version with the error is now the backup.
file-restored-input = Backup restored and invalid text discarded.
input-discarded = Invalid text has been discarded.
gone-key =
    { $named ->
        [no] The unnamed key is gone because the file was changed.
       *[yes] The key “{ $name }” is gone because the file was changed.
    }
gone-page =
    { $named ->
        [no] The unnamed page is gone because the file was changed.
       *[yes] The page “{ $name }” is gone because the file was changed.
    }
gone-device =
    { $named ->
        [no] The unnamed device is gone because the file was changed.
       *[yes] The device “{ $name }” is gone because the file was changed.
    }
# The question before the window closes.
close-not-saved = Your last change is not saved
close-invalid = Some text is invalid and will not be saved
close-invalid-where = It is marked in red.
close-both =
    { $reason }

    Some text is invalid and will not be saved.
close-stay = Keep editing
close-anyway = Close anyway
# For the log.
file-not-opened = The file cannot be opened: { $error }
file-not-restored = The backup has not been restored: { $error }
file-not-created = The file has not been created again: { $error }
file-not-written = A change has not been saved: { $error }

### The settings window: pages and keys

# With three spaces between two shortcuts. A line breaks only there or not at all.
keys-hint-move = Alt+Arrows: move   Alt+Page Up/Down: other page
keys-hint-edit = Ctrl+D: duplicate   Delete: delete key
keys-count = { $count } of { $most } keys
keys-of-page =
    { $named ->
        [no] Keys of the unnamed page
       *[yes] Keys of the page “{ $name }”
    }
key-add = Add key
key-none = Select a key to edit it, or add a new one with +.
key-none-selected = No key is selected.
key-name = Name
key-icon = Icon
key-icon-change = Change icon
key-action-change = Change action
# What a program gets besides its name, such as an address to open.
key-arguments = Launch options
key-hold = Hold to activate
key-hold-hint = Only reacts when you hold the key for a moment
key-duplicate = Duplicate
# The shortcuts for duplicating and for deleting.
key-duplicate-shortcut = Ctrl+D
key-delete-shortcut = Delete
key-gone = This key no longer exists.
key-changed = The key has been changed elsewhere in the meantime.
key-no-program = This key no longer starts a program.
page-add = Add page
page-edit = Edit page
page-edit-hint = Rename, move or delete this page
page-rename = Rename
page-left = Move left
page-right = Move right
page-list = Pages
page-name = Page name
page-unnamed = Unnamed
# What a new page is called. This goes to the configuration.
page-new = New page
page-new-number = New page { $number }
page-gone = This page no longer exists.
page-changed = The page has been changed elsewhere in the meantime.
page-full =
    { $named ->
        [no] The unnamed page is full. It can have up to { $most } keys.
       *[yes] The page “{ $name }” is full. It can have up to { $most } keys.
    }
page-last = The last page cannot be deleted.
name-missing = Please enter a name.
name-too-long = The name is too long. It can have up to { $most } characters.

### The settings window: what a key does

# The title of a list with the kinds below, and “Noctalia” and “Deck”, which are names.
action-kind = Kind of action
action-program = Program
action-workspace = Workspace
action-command = Command
program-search = Search programs
program-list = Installed programs
program-terminal = Opens a terminal
program-in-terminal = { $description } · in a terminal
program-none = No program found
program-none-hint = You can enter a script of your own under “Command” on the left.
program-not-installed = “{ $name }” is not installed.
program-not-found = The deck cannot find “{ $program }”. Use the full path: { $path }
# What is wrong and, right after it, what to do about it.
program-takes-nothing = “{ $name }” does not take launch options.
program-takes-nothing-advice = Delete them, or enter the program together with them as a command.
program-takes-no-option = “{ $name }” would treat “{ $option }” as a file name.
program-takes-no-option-advice = If you need such options, enter the program as a command, for example “firefox --private-window”.
program-missing-advice = Choose something else or delete the key.
# This also becomes the label of the key and goes to the configuration.
workspace-number = Workspace { $number }
workspace-which = Which workspace?
workspace-other = Another one
workspace-field = Number or name
workspace-empty = The name is empty.
command-which = Which command?
# What the command in the example shows.
command-example = Hello world
command-hint = The command starts directly, without a shell: quotes keep words together, but $HOME, | and > have no effect.
command-secrets = Do not enter passwords or tokens here: if the command fails, its output may appear in the log.
command-open-quote = The closing quotation mark { $quote } is missing.
command-open-escape = A character is missing after the last \.
# What else is on offer, each with a few words about it. A name is also the label of
# the key and goes to the configuration, unless there is a shorter label. A key has the
# room of about 15 letters.
offer-hide = Hide deck
offer-hide-hint = An arrow at the bottom edge brings it back
offer-settings = Settings
offer-settings-hint = Opens this window
offer-control = Control center
offer-control-hint = Open or close the quick settings
offer-notifications = Notifications
offer-notifications-label = Notifications
offer-notifications-hint = Open or close them in the control center
offer-launcher = Launcher
offer-launcher-hint = Search and start programs
offer-clipboard = Clipboard
offer-clipboard-hint = Open or close its history
offer-region = Region screenshot
offer-region-label = Region
offer-region-hint = Select a part of the screen
offer-screen = Fullscreen screenshot
offer-screen-label = Full screen
offer-screen-hint = The whole screen
offer-color = Color picker
offer-color-label = Color picker
offer-color-hint = Copy a color from the screen
offer-awake = Keep awake
offer-awake-hint = Keep the screen on, or let it turn off again
offer-lock = Lock
offer-lock-hint = Lock the screen right away
offer-session = Session menu
offer-session-hint = Log out, restart, shut down

### The settings window: the icon of a key

icon-choose = Choose icon
icon-search = Search icons
icon-plain = Single color
icon-programs = Programs
icon-list = Icons
icon-none = No icon found
icon-none-hint = Try a simple word, for example “camera”, “folder” or “audio”.
icon-characters = One or two characters
icon-or-characters = Or use one or two characters:
icon-characters-missing = Enter one or two characters.
icon-characters-too-many = There is no room for more than two characters.

### The settings window: Home Assistant

devices-on-deck = On the deck
devices-on-deck-list = Devices on the deck
devices-none =
    No devices yet.
    Choose on the right what the deck should show.
# With three spaces between two shortcuts. A line breaks only there.
devices-hint = Alt+Arrows: move   Alt+Home: to the top   Delete: remove
devices-count =
    { $count ->
        [one] { $count } device
       *[other] { $count } devices
    }
devices-found = { $count } of { $all }
# Stands above the devices that the deck shows only after a swipe.
devices-swipe = Swipe to see the rest
devices-pair = These two share a row on the deck
devices-available = Available
devices-available-list = Available devices
devices-reload = Reload
devices-search = Search devices
devices-search-hint = Name, area or ID
# The other three filters are the headings of `ledgedeck ha list`. All four have to fit
# into the smallest window.
devices-all = All
devices-nothing = Nothing found
devices-nothing-hint = No device matches the search and the filters.
devices-loading = Loading devices…
devices-incomplete = Home Assistant does not share all details with this user. Areas may be missing, and hidden devices may appear in the list.
devices-not-loaded = Devices not loaded
devices-not-requested = The devices cannot be requested: { $error }.
devices-not-set-up = Connect the deck to Home Assistant, and your devices will appear here.
devices-set-up = Set up connection
devices-rejected-title = Login rejected
devices-rejected = Home Assistant no longer accepts the saved token. Please sign in again.
devices-unavailable = You can still rename, reorder and remove the devices you have chosen.
# Home Assistant calls rooms “areas” in English.
device-area = Area
device-all-areas = All areas
device-no-area = No area
device-hidden = { $area } · hidden in Home Assistant
device-inactive = { $area } · not active in Home Assistant
device-missing = Not found in Home Assistant
device-other-name = { $detail } · on the deck “{ $name }”
# For screen readers.
device-label = { $name }, { $kind }, { $detail }
device-label-chosen = { $name }, { $kind }, { $detail }, is on the deck
kind-light = Light
kind-climate = Climate
kind-sensor = Sensor
device-drag = Drag, or use Alt+arrow keys
device-name = Name on the deck
device-remove = Remove from the deck
device-remove-hint = Remove from the deck (Delete)
device-gone = This device is no longer on the deck.
device-there = This device is already on the deck.

### The settings window: connections

link-online = Connected
link-connecting = Connecting…
link-connecting-hint = With Discord this can take half a minute.
link-offline = Unavailable
link-offline-hint = Is { $service } running? The deck keeps trying.
link-offline-hint-address = Is { $service } running at { $address }? The deck keeps trying.
link-expired = Login expired
link-expired-hint = { $service } no longer accepts the previous login.
# The address in the configuration has changed since the login. Also in the section
# “Home Assistant”, instead of the devices.
link-other-address = Login is for a different address
link-other-address-hint = The configuration now says { $address }. Only sign in again if that is your Home Assistant.
link-new = Not set up yet
link-new-discord = Lets the deck show your mic and sound in Discord and turn them on or off.
link-new-home = Lets the deck control lights and climate devices and show sensors.
link-checking = Checking…
link-no-deck = Deck is not running
link-unknown = Status unknown
link-unknown-hint = Restart the deck, and the status will appear here.
# Three buttons for signing in: although there is a login, because it does not work
# any more, and for the first time.
link-renew = Renew login
link-sign-in-again = Sign in again
link-set-up = Set up
deck-start = Start deck
deck-restart = Restart deck
deck-starting = The deck is starting.
deck-not-starting = The deck could not be started
deck-not-installed = The deck is not installed
deck-not-installed-hint = For the deck to start by itself, it has to be set up as a service. To do so, run ./install.sh in the folder with the source code of LedgeDeck.
deck-log = Log
deck-log-show = Show log
deck-log-label = Deck log
deck-log-copied = Log copied
deck-log-empty = The log is empty
deck-log-empty-hint = When the deck runs as a service, its messages appear here.
deck-log-unreadable = The log cannot be read
tool-not-starting = { $name } could not be started: { $error }
tool-silent = { $name } does not respond.
tool-silent-because = { $name } does not respond: { $error }
tool-failed = { $name } failed.
tool-says = { $name } says: { $line }
# For the log.
deck-unknown = The status of the deck is unknown: { $error }
deck-tells-nothing = { $owner } does not say how the deck is connected: { $error }

### The settings window: signing in

login-moment = One moment…
login-id-hint = The long number under “General Information” in your Discord app.
login-token-hint = It stays hidden and is stored only in the keyring.
login-open-page = Open in browser
login-no-browser = No browser was found to open this page.
login-copy = Copy { $text }
login-failed = That did not work
login-failed-because = Not signed in. { $reason }
login-not-starting = The login could not be started: { $error }.
login-page-not-opened = The page cannot be opened: { $error }
