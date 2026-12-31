//! The two large tiles for microphone and sound. They say "muted" only while
//! Discord confirms it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::pango::EllipsizeMode;
use gtk::prelude::*;

use super::gesture::{Kind, Outcome};
use super::touch::{PRESSED, TouchInput};
use super::{GAP, svg};
use crate::discord::{DiscordCmd, DiscordState};
use crate::fl;
use crate::state::{Command, Link};

/// Edge length of a tile: two of them and the gap fill the zone.
const SIZE: i32 = 212;
const SYMBOL_SIZE: i32 = 84;
const SPINNER_SIZE: i32 = 20;

/// How long "not confirmed" stays readable, however quickly it is over.
const ERROR_SHOWN: Duration = Duration::from_secs(2);

/// Nobody reacts that fast to what a tile shows. A finger that comes down
/// sooner was meant for the view before.
const REACTION: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Mic,
    Sound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symbol {
    Mic,
    MicOff,
    Headphones,
    HeadphonesOff,
    Warning,
}

impl Symbol {
    /// Drawn for the deck, so that no icon theme can change what they mean.
    /// They take the colour of the text.
    fn paintable(self) -> gtk::Svg {
        svg(match self {
            Self::Mic => include_bytes!("../../data/icons/mic.svg"),
            Self::MicOff => include_bytes!("../../data/icons/mic-off.svg"),
            Self::Headphones => include_bytes!("../../data/icons/headphones.svg"),
            Self::HeadphonesOff => include_bytes!("../../data/icons/headphones-off.svg"),
            Self::Warning => include_bytes!("../../data/icons/warning.svg"),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// Confirmed and on.
    On,
    /// Confirmed and off: the only one that is filled with red.
    Off,
    /// A change is under way.
    Waiting,
    Unconfirmed,
    /// Discord is out of reach.
    Grey,
}

impl Style {
    fn class(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::Waiting => "waiting",
            Self::Unconfirmed => "unconfirmed",
            Self::Grey => "grey",
        }
    }
}

/// What a tile says. The words depend on the language, the meaning does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Text {
    Connecting,
    NotConnected,
    SignIn,
    Switching,
    Unconfirmed,
    MicOn,
    MicMuted,
    SoundOn,
    SoundDeafened,
}

impl Text {
    fn words(self) -> String {
        match self {
            Self::Connecting => fl!("discord-connecting"),
            Self::NotConnected => fl!("discord-not-connected"),
            Self::SignIn => fl!("discord-sign-in"),
            Self::Switching => fl!("discord-switching"),
            Self::Unconfirmed => fl!("discord-unconfirmed"),
            Self::MicOn => fl!("discord-mic-on"),
            Self::MicMuted => fl!("discord-mic-muted"),
            Self::SoundOn => fl!("discord-sound-on"),
            Self::SoundDeafened => fl!("discord-sound-deafened"),
        }
    }
}

/// What a tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct View {
    symbol: Symbol,
    text: Text,
    /// Says what helps.
    hint: bool,
    style: Style,
}

impl View {
    /// `since_error` counts from when the latest error has appeared. `None` if
    /// there was none, or if an open microphone has been confirmed since.
    fn of(side: Side, state: DiscordState, since_error: Option<Duration>) -> Self {
        let error_shown = since_error.is_some_and(|age| age < ERROR_SHOWN);
        if error_shown && !confirms_open(state) {
            return Self::UNCONFIRMED;
        }
        let voice = match (state.link, state.voice) {
            (Link::Online, Some(voice)) => voice,
            (Link::Online | Link::Connecting, _) => {
                return Self::plain(side, Text::Connecting, Style::Grey);
            }
            (Link::Offline, _) => return Self::plain(side, Text::NotConnected, Style::Grey),
            (Link::NeedsLogin, _) => {
                return Self {
                    hint: true,
                    ..Self::plain(side, Text::SignIn, Style::Grey)
                };
            }
        };
        if state.error {
            return Self::UNCONFIRMED;
        }
        if state.pending {
            // Not the previous symbol: a crossed microphone may be open by now.
            return Self::plain(side, Text::Switching, Style::Waiting);
        }
        let (symbol, text, style) = match side {
            Side::Mic if voice.mic_silent() => (Symbol::MicOff, Text::MicMuted, Style::Off),
            Side::Mic => (Symbol::Mic, Text::MicOn, Style::On),
            Side::Sound if voice.deaf => (Symbol::HeadphonesOff, Text::SoundDeafened, Style::Off),
            Side::Sound => (Symbol::Headphones, Text::SoundOn, Style::On),
        };
        Self {
            symbol,
            text,
            hint: false,
            style,
        }
    }

    const UNCONFIRMED: Self = Self {
        symbol: Symbol::Warning,
        text: Text::Unconfirmed,
        hint: false,
        style: Style::Unconfirmed,
    };

    /// Without a claim about the state: the symbol only names the side.
    fn plain(side: Side, text: Text, style: Style) -> Self {
        Self {
            symbol: match side {
                Side::Mic => Symbol::Mic,
                Side::Sound => Symbol::Headphones,
            },
            text,
            hint: false,
            style,
        }
    }

    /// What a tap on this view of `state` does. Nothing unless the view shows a
    /// confirmed state: the commands toggle, so whoever cannot see the state
    /// might open a microphone they mean to mute.
    fn command(self, side: Side, state: DiscordState) -> Option<DiscordCmd> {
        let seen = state.voice?;
        matches!(self.style, Style::On | Style::Off).then_some(match side {
            Side::Mic => DiscordCmd::ToggleMic { seen },
            Side::Sound => DiscordCmd::ToggleDeaf { seen },
        })
    }
}

fn confirms_open(state: DiscordState) -> bool {
    state.link == Link::Online
        && state.voice.is_some_and(|voice| !voice.mic_silent())
        && !state.pending
        && !state.error
}

/// The latest state and what is still to be seen of an error. Times count from
/// any fixed moment.
struct Shown {
    state: DiscordState,
    error_at: Option<Duration>,
}

impl Shown {
    fn new() -> Self {
        Self {
            state: DiscordState::unknown(Link::Offline),
            error_at: None,
        }
    }

    fn update(&mut self, state: DiscordState, now: Duration) {
        if state.error && !self.state.error {
            self.error_at = Some(now);
        } else if confirms_open(state) {
            self.error_at = None;
        }
        self.state = state;
    }

    fn view(&self, side: Side, now: Duration) -> View {
        let since_error = self.error_at.map(|at| now.saturating_sub(at));
        View::of(side, self.state, since_error)
    }
}

/// The view on a tile and what a finger on it does. Times count from any fixed
/// moment.
struct Face {
    side: Side,
    view: Option<View>,
    /// When `view` took the place of another one.
    since: Duration,
    /// The user has decided by what was there when the finger went down.
    press: Option<DiscordCmd>,
}

impl Face {
    fn new(side: Side) -> Self {
        Self {
            side,
            view: None,
            since: Duration::ZERO,
            press: None,
        }
    }

    /// Returns whether the view is another one than before. That voids a press,
    /// even if the former view comes back.
    fn show(&mut self, view: View, now: Duration) -> bool {
        if self.view == Some(view) {
            return false;
        }
        self.view = Some(view);
        self.since = now;
        self.press = None;
        true
    }

    /// `at` is when the finger came down. That can be before the view changed,
    /// if the user interface was busy.
    fn press(&mut self, state: DiscordState, at: Duration) {
        let unseen = at.saturating_sub(self.since) < REACTION;
        self.press = self
            .view
            // Switching something on can open the microphone. Silencing it never
            // has to wait.
            .filter(|view| !(unseen && view.style == Style::Off))
            .and_then(|view| view.command(self.side, state));
    }

    fn release(&mut self) -> Option<DiscordCmd> {
        self.press.take()
    }
}

/// The tiles for both sides, next to each other.
#[derive(Clone)]
pub struct VoiceTiles(Rc<Inner>);

struct Inner {
    row: gtk::Box,
    tiles: [Tile; 2],
    shown: RefCell<Shown>,
    born: Instant,
}

impl VoiceTiles {
    pub fn new(touch: &TouchInput) -> Self {
        let row = gtk::Box::builder().spacing(GAP).build();
        let tiles = [
            Tile::new(Side::Mic, &fl!("discord-mic")),
            Tile::new(Side::Sound, &fl!("discord-sound")),
        ];
        for tile in &tiles {
            row.append(&tile.widget);
        }
        let voice = Self(Rc::new(Inner {
            row,
            tiles,
            shown: RefCell::new(Shown::new()),
            born: Instant::now(),
        }));
        for (index, tile) in voice.0.tiles.iter().enumerate() {
            // Weak: the targets belong to the touch input, not to the tiles.
            let weak = Rc::downgrade(&voice.0);
            let was_pressed = Cell::new(false);
            let input = touch.clone();
            tile.widget.connect_css_classes_notify(move |widget| {
                // The other classes change as well, also below the finger.
                let pressed = widget.has_css_class(PRESSED);
                if !was_pressed.replace(pressed)
                    && pressed
                    && let Some(inner) = weak.upgrade()
                {
                    let state = inner.shown.borrow().state;
                    let mut face = inner.tiles[index].face.borrow_mut();
                    let at = input.pressed_at();
                    face.press(state, at.saturating_duration_since(inner.born));
                }
            });
            let weak = Rc::downgrade(&voice.0);
            touch.add_target(&tile.widget, Kind::Key { hold: false }, move |outcome| {
                let inner = weak.upgrade()?;
                let command = inner.tiles[index].face.borrow_mut().release();
                command
                    .filter(|_| outcome == Outcome::Tap)
                    .map(Command::Discord)
            });
        }
        voice.render();
        voice
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.0.row
    }

    pub fn show(&self, state: DiscordState) {
        let inner = &self.0;
        let now = inner.born.elapsed();
        inner.shown.borrow_mut().update(state, now);
        if inner.shown.borrow().error_at == Some(now) {
            let voice = self.clone();
            // A millisecond more, as timers count in whole ones.
            glib::timeout_add_local_once(ERROR_SHOWN + Duration::from_millis(1), move || {
                voice.render();
            });
        }
        self.render();
    }

    fn render(&self) {
        let now = self.0.born.elapsed();
        for tile in &self.0.tiles {
            tile.show(self.0.shown.borrow().view(tile.side, now), now);
        }
    }
}

struct Tile {
    side: Side,
    face: RefCell<Face>,
    widget: gtk::Box,
    symbol: gtk::Image,
    spinner: gtk::Image,
    text: gtk::Label,
    hint: gtk::Box,
}

impl Tile {
    fn new(side: Side, name: &str) -> Self {
        let heading = gtk::Label::builder()
            .label(name)
            .css_classes(["heading"])
            .build();
        let symbol = gtk::Image::builder()
            .pixel_size(SYMBOL_SIZE)
            .vexpand(true)
            .build();
        let spinner = gtk::Image::builder()
            .pixel_size(SPINNER_SIZE)
            .css_classes(["spinner"])
            .build();
        spinner.set_paintable(Some(&svg(include_bytes!("../../data/icons/spinner.svg"))));
        let text = gtk::Label::builder().css_classes(["state"]).build();
        let line = gtk::Box::builder()
            .css_classes(["line"])
            .halign(gtk::Align::Center)
            .build();
        line.append(&spinner);
        line.append(&text);
        let hint = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["hint"])
            .build();
        // Rather cut off than wider than the tile.
        let line_of_hint = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .ellipsize(EllipsizeMode::End)
                .build()
        };
        let advice = line_of_hint("advice");
        advice.set_label(&fl!("open-settings"));
        // Helps as well as the settings.
        let command = line_of_hint("command");
        command.set_label(&fl!("or-setup-discord"));
        hint.append(&advice);
        hint.append(&command);

        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["voice-tile"])
            .width_request(SIZE)
            .height_request(SIZE)
            .build();
        widget.append(&heading);
        widget.append(&symbol);
        widget.append(&line);
        widget.append(&hint);
        Self {
            side,
            face: RefCell::new(Face::new(side)),
            widget,
            symbol,
            spinner,
            text,
            hint,
        }
    }

    fn show(&self, view: View, now: Duration) {
        let previous = self.face.borrow().view;
        if !self.face.borrow_mut().show(view, now) {
            return;
        }
        if let Some(previous) = previous {
            self.widget.remove_css_class(previous.style.class());
        }
        // It has nothing to do with this view.
        self.widget.remove_css_class(PRESSED);
        self.widget.add_css_class(view.style.class());
        self.symbol.set_paintable(Some(&view.symbol.paintable()));
        self.spinner.set_visible(view.style == Style::Waiting);
        self.text.set_label(&view.text.words());
        self.hint.set_visible(view.hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::Voice;
    use crate::i18n::{Language, speak};

    const LINKS: [Link; 4] = [
        Link::Offline,
        Link::Connecting,
        Link::Online,
        Link::NeedsLogin,
    ];

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn online(mute: bool, deaf: bool) -> DiscordState {
        DiscordState {
            link: Link::Online,
            voice: Some(Voice { mute, deaf }),
            pending: false,
            error: false,
        }
    }

    fn view(symbol: Symbol, text: Text, style: Style) -> View {
        View {
            symbol,
            text,
            hint: false,
            style,
        }
    }

    /// Every state with every age of an error.
    fn all() -> Vec<(DiscordState, Option<Duration>)> {
        let mut all = Vec::new();
        let voices = [
            None,
            Some((false, false)),
            Some((true, false)),
            Some((false, true)),
            Some((true, true)),
        ];
        for link in LINKS {
            for voice in voices {
                for (pending, error) in [(false, false), (true, false), (false, true), (true, true)]
                {
                    let state = DiscordState {
                        link,
                        voice: voice.map(|(mute, deaf)| Voice { mute, deaf }),
                        pending,
                        error,
                    };
                    let ages = [None, Some(0), Some(1999), Some(2000), Some(3_600_000)];
                    all.extend(ages.map(|age| (state, age.map(at))));
                }
            }
        }
        all
    }

    /// The rule above all others.
    #[test]
    fn silence_is_claimed_only_with_a_plain_confirmation() {
        let mut claims = 0;
        for (state, since_error) in all() {
            let confirmed = state.link == Link::Online
                && state.voice.is_some_and(Voice::mic_silent)
                && !state.pending
                && !state.error;
            let mic = View::of(Side::Mic, state, since_error);
            let case = format!("{state:?} {since_error:?} {mic:?}");
            if mic.text == Text::MicMuted || mic.style == Style::Off {
                assert!(confirmed, "{case}");
                claims += 1;
            }
            // Text and look always come together.
            assert_eq!(
                mic.text == Text::MicMuted,
                mic.style == Style::Off,
                "{case}"
            );
            let sound = View::of(Side::Sound, state, since_error);
            let deaf = confirmed && state.voice.is_some_and(|voice| voice.deaf);
            if sound.text == Text::SoundDeafened || sound.style == Style::Off {
                assert!(deaf, "{state:?} {since_error:?} {sound:?}");
            }
            assert_eq!(sound.text == Text::SoundDeafened, sound.style == Style::Off);
        }
        // Three silent states, each without an error or with one that is over.
        assert_eq!(claims, 3 * 3);
    }

    #[test]
    fn every_combination_has_its_look() {
        for (state, since_error) in all() {
            let case = format!("{state:?} {since_error:?}");
            let mic = View::of(Side::Mic, state, since_error);
            let sound = View::of(Side::Sound, state, since_error);
            let plain = !state.pending && !state.error;
            let recent = since_error.is_some_and(|age| age < at(2000));
            let open = state.link == Link::Online
                && plain
                && state.voice.is_some_and(|voice| !voice.mic_silent());

            let both = |text, style| {
                for (view, symbol) in [(mic, Symbol::Mic), (sound, Symbol::Headphones)] {
                    assert_eq!((view.symbol, view.text), (symbol, text), "{case}");
                    assert_eq!(view.style, style, "{case}");
                }
            };
            match (state.link, state.voice) {
                _ if recent && !open => {
                    let expected = view(Symbol::Warning, Text::Unconfirmed, Style::Unconfirmed);
                    assert_eq!((mic, sound), (expected, expected), "{case}");
                }
                (Link::Offline, _) => both(Text::NotConnected, Style::Grey),
                (Link::NeedsLogin, _) => both(Text::SignIn, Style::Grey),
                (Link::Connecting, _) | (Link::Online, None) => both(Text::Connecting, Style::Grey),
                (Link::Online, Some(_)) if state.error => {
                    let expected = view(Symbol::Warning, Text::Unconfirmed, Style::Unconfirmed);
                    assert_eq!((mic, sound), (expected, expected), "{case}");
                }
                (Link::Online, Some(voice)) => {
                    let (mic_symbol, mic_text, mic_style) = if voice.mic_silent() {
                        (Symbol::MicOff, Text::MicMuted, Style::Off)
                    } else {
                        (Symbol::Mic, Text::MicOn, Style::On)
                    };
                    let (sound_symbol, sound_text, sound_style) = if voice.deaf {
                        (Symbol::HeadphonesOff, Text::SoundDeafened, Style::Off)
                    } else {
                        (Symbol::Headphones, Text::SoundOn, Style::On)
                    };
                    if state.pending {
                        // Never crossed out: it may be open already.
                        both(Text::Switching, Style::Waiting);
                    } else {
                        assert_eq!(mic, view(mic_symbol, mic_text, mic_style), "{case}");
                        let expected = view(sound_symbol, sound_text, sound_style);
                        assert_eq!(sound, expected, "{case}");
                    }
                }
            }
            let hint = mic.text == Text::SignIn;
            assert_eq!((mic.hint, sound.hint), (hint, hint), "{case}");
        }
    }

    /// Microphone and sound, each on or off. Without sound Discord also closes the
    /// microphone.
    #[test]
    fn the_four_states_of_a_working_connection() {
        let texts = |state| {
            [Side::Mic, Side::Sound].map(|side| {
                let view = View::of(side, state, None);
                (view.text, view.style)
            })
        };
        let (mic_on, muted) = ((Text::MicOn, Style::On), (Text::MicMuted, Style::Off));
        let sound_on = (Text::SoundOn, Style::On);
        let deafened = (Text::SoundDeafened, Style::Off);
        assert_eq!(texts(online(false, false)), [mic_on, sound_on]);
        assert_eq!(texts(online(true, false)), [muted, sound_on]);
        assert_eq!(texts(online(false, true)), [muted, deafened]);
        assert_eq!(texts(online(true, true)), [muted, deafened]);
        let offline = (Text::NotConnected, Style::Grey);
        // Also before the integration has said anything.
        assert_eq!(texts(Shown::new().state), [offline, offline]);
    }

    /// Nothing but these two says that nobody hears or is heard.
    #[test]
    fn every_text_has_its_words_in_both_languages() {
        for (text, en, de) in [
            (Text::Connecting, "Connecting…", "Verbinde …"),
            (Text::NotConnected, "Not connected", "Nicht verbunden"),
            (Text::SignIn, "Sign in", "Neu anmelden"),
            (Text::Switching, "Switching…", "Schaltet …"),
            (Text::Unconfirmed, "Not confirmed", "Nicht bestätigt"),
            (Text::MicOn, "On", "An"),
            (Text::MicMuted, "Muted", "Stumm"),
            (Text::SoundOn, "On", "An"),
            (Text::SoundDeafened, "Off", "Aus"),
        ] {
            for (language, words) in [(Language::En, en), (Language::De, de)] {
                let _language = speak(language);
                assert_eq!(text.words(), words);
            }
        }
    }

    /// Whoever sees no confirmed state cannot know what a tap would do.
    #[test]
    fn only_a_confirmed_state_can_be_switched() {
        for (state, since_error) in all() {
            for side in [Side::Mic, Side::Sound] {
                let view = View::of(side, state, since_error);
                let confirmed = matches!(view.style, Style::On | Style::Off);
                let expected = confirmed.then(|| toggle(side, state));
                let mut face = pressed(side, view, state);
                assert_eq!(face.release(), expected, "{state:?} {since_error:?}");
                // Every press counts once.
                assert_eq!(face.release(), None);
            }
        }
    }

    fn toggle(side: Side, state: DiscordState) -> DiscordCmd {
        let seen = state.voice.unwrap();
        match side {
            Side::Mic => DiscordCmd::ToggleMic { seen },
            Side::Sound => DiscordCmd::ToggleDeaf { seen },
        }
    }

    /// The finger has come down long after the view.
    fn pressed(side: Side, view: View, state: DiscordState) -> Face {
        let mut face = Face::new(side);
        assert!(face.show(view, at(0)));
        face.press(state, at(10_000));
        face
    }

    /// The user has decided by what was there when the finger went down.
    #[test]
    fn a_press_does_nothing_if_the_tile_has_changed_meanwhile() {
        for side in [Side::Mic, Side::Sound] {
            for (before, before_error) in all() {
                for (after, after_error) in all() {
                    let seen = View::of(side, before, before_error);
                    let now = View::of(side, after, after_error);
                    let accepts = matches!(seen.style, Style::On | Style::Off);
                    // With the state of then, even if the tile looks the same.
                    let expected = (accepts && seen == now).then(|| toggle(side, before));
                    let mut face = pressed(side, seen, before);
                    assert_eq!(face.show(now, at(10_100)), seen != now);
                    // It makes no difference if the first view comes back.
                    let mut returned = pressed(side, seen, before);
                    returned.show(now, at(10_100));
                    returned.show(seen, at(10_200));
                    for mut face in [face, returned] {
                        assert_eq!(face.release(), expected, "{side:?} {before:?} {after:?}");
                    }
                }
            }
        }
    }

    /// Muting takes too long, the user presses again, and the confirmation appears
    /// below the finger.
    #[test]
    fn a_second_press_does_not_undo_a_late_confirmation() {
        let mut shown = Shown::new();
        shown.update(failed(false, false), at(0));
        shown.update(online(true, false), at(5));
        let mut face = Face::new(Side::Mic);
        let begin = shown.view(Side::Mic, at(1950));
        assert_eq!(begin.text, Text::Unconfirmed);
        face.show(begin, at(5));
        face.press(shown.state, at(1950));
        let end = shown.view(Side::Mic, at(2050));
        assert_eq!(end.text, Text::MicMuted);
        face.show(end, at(2050));
        assert_eq!(face.release(), None);
    }

    /// Whoever means to mute must not open what has been muted just before the
    /// finger came down.
    #[test]
    fn nothing_is_switched_on_before_the_user_can_have_seen_that_it_is_off() {
        for side in [Side::Mic, Side::Sound] {
            for (mute, deaf) in [(false, false), (true, false), (false, true), (true, true)] {
                let state = online(mute, deaf);
                let view = View::of(side, state, None);
                for (wait, seen) in [(0, false), (299, false), (300, true), (5000, true)] {
                    let mut face = Face::new(side);
                    face.show(View::of(side, Shown::new().state, None), at(0));
                    face.show(view, at(10_000));
                    // The same view once more is no change.
                    face.show(view, at(10_000 + wait));
                    face.press(state, at(10_000 + wait));
                    // Silencing never has to wait.
                    let counts = seen || view.style == Style::On;
                    let expected = counts.then(|| toggle(side, state));
                    assert_eq!(face.release(), expected, "{side:?} {state:?} {wait}");
                }
            }
        }
    }

    /// The user interface has hung: the tap is from before, for the view of then.
    #[test]
    fn a_finger_that_came_down_before_the_view_never_switches_anything_on() {
        for side in [Side::Mic, Side::Sound] {
            for (mute, deaf) in [(false, false), (true, false), (false, true), (true, true)] {
                let state = online(mute, deaf);
                let view = View::of(side, state, None);
                let mut face = Face::new(side);
                face.show(View::of(side, Shown::new().state, None), at(0));
                face.show(view, at(10_000));
                face.press(state, at(7000));
                let expected = (view.style == Style::On).then(|| toggle(side, state));
                assert_eq!(face.release(), expected, "{side:?} {state:?}");
            }
        }
    }

    fn failed(mute: bool, deaf: bool) -> DiscordState {
        DiscordState {
            error: true,
            ..online(mute, deaf)
        }
    }

    fn mic(shown: &Shown, ms: u64) -> Text {
        shown.view(Side::Mic, at(ms)).text
    }

    #[test]
    fn an_error_stays_for_two_seconds() {
        let mut shown = Shown::new();
        shown.update(failed(false, false), at(1000));
        shown.update(online(true, false), at(1003));
        assert_eq!(mic(&shown, 1003), Text::Unconfirmed);
        // The same state once more changes nothing.
        shown.update(online(true, true), at(2000));
        assert_eq!(mic(&shown, 2999), Text::Unconfirmed);
        assert_eq!(shown.view(Side::Sound, at(2999)).text, Text::Unconfirmed);
        assert_eq!(mic(&shown, 3000), Text::MicMuted);
    }

    #[test]
    fn an_error_that_lasts_longer_ends_with_its_flag() {
        let mut shown = Shown::new();
        shown.update(failed(true, false), at(0));
        assert_eq!(mic(&shown, 5000), Text::Unconfirmed);
        shown.update(online(true, false), at(5000));
        assert_eq!(mic(&shown, 5000), Text::MicMuted);
        // The next one counts from its own beginning.
        shown.update(failed(true, false), at(6000));
        shown.update(online(true, false), at(6001));
        assert_eq!(mic(&shown, 7999), Text::Unconfirmed);
        assert_eq!(mic(&shown, 8000), Text::MicMuted);
    }

    #[test]
    fn a_confirmed_open_microphone_is_shown_at_once() {
        let mut shown = Shown::new();
        shown.update(failed(true, false), at(0));
        shown.update(online(false, false), at(5));
        assert_eq!(mic(&shown, 5), Text::MicOn);
        assert_eq!(shown.view(Side::Sound, at(5)).text, Text::SoundOn);
        // The error has been answered and does not come back.
        shown.update(online(true, false), at(500));
        assert_eq!(mic(&shown, 500), Text::MicMuted);
    }

    /// The protection asks again right after the failure: the microphone is
    /// open, but that is about to change.
    #[test]
    fn an_open_microphone_with_a_change_under_way_does_not_end_the_error() {
        let mut shown = Shown::new();
        shown.update(failed(false, false), at(0));
        let pending = DiscordState {
            pending: true,
            ..online(false, false)
        };
        shown.update(pending, at(5));
        assert_eq!(mic(&shown, 5), Text::Unconfirmed);
        shown.update(online(true, false), at(100));
        assert_eq!(mic(&shown, 100), Text::Unconfirmed);
        assert_eq!(mic(&shown, 2000), Text::MicMuted);
    }
}
