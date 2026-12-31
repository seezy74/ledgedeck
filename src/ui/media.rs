//! The media card in the left zone: cover, texts and three buttons.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::pango::EllipsizeMode;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::gesture::{Kind, Outcome};
use super::picture::{self, Fit};
use super::touch::TouchInput;
use super::volume::VolumeRow;
use crate::audio::Output;
use crate::fl;
use crate::media::{MediaCmd, MediaState};
use crate::state::Command;

/// Together with border and padding from style.css: 436 wide and 284 high.
const COVER: i32 = 88;
const BUTTON_HEIGHT: i32 = 80;
/// How long the previous cover may stay next to another one's title.
const STALE: Duration = Duration::from_millis(150);

const NO_COVER: &str = "audio-x-generic-symbolic";
const PREVIOUS: &str = "media-skip-backward-symbolic";
const PLAY: &str = "media-playback-start-symbolic";
const PAUSE: &str = "media-playback-pause-symbolic";
const NEXT: &str = "media-skip-forward-symbolic";

/// What the card shows for a state.
struct View<'a> {
    title: Cow<'a, str>,
    artist: &'a str,
    /// Symbol and text.
    status: Option<(&'static str, String)>,
    /// Symbol of the middle button.
    play: &'static str,
    /// Previous, play or pause, next.
    enabled: [bool; 3],
}

impl<'a> View<'a> {
    fn of(state: Option<&'a MediaState>) -> Self {
        let Some(state) = state else {
            return Self {
                title: fl!("media-nothing").into(),
                artist: "",
                status: None,
                play: PLAY,
                enabled: [false; 3],
            };
        };
        let (status, play) = if state.playing {
            ((PLAY, fl!("media-playing")), PAUSE)
        } else {
            ((PAUSE, fl!("media-paused")), PLAY)
        };
        Self {
            title: state.title.as_str().into(),
            artist: &state.artist,
            status: Some(status),
            play,
            enabled: [state.can_prev, state.can_play_pause, state.can_next],
        }
    }
}

/// Which cover is wanted. Loading takes a while, and only the latest counts.
#[derive(Default)]
struct CoverSlot {
    /// Path and title: some players reuse one file for every track.
    wanted: Option<(PathBuf, String)>,
    latest: u64,
    /// The file of the picture on the screen, `None` for the neutral symbol.
    shown: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
enum Change {
    Keep,
    /// Back to the neutral symbol.
    Clear,
    /// The number to ask [`CoverSlot::is_latest`] with.
    Load(u64),
}

impl CoverSlot {
    fn want(&mut self, wanted: Option<(PathBuf, String)>) -> Change {
        if self.wanted == wanted {
            return Change::Keep;
        }
        self.wanted = wanted;
        self.latest += 1;
        match self.wanted {
            Some(_) => Change::Load(self.latest),
            None => {
                self.shown = None;
                Change::Clear
            }
        }
    }

    fn is_latest(&self, number: u64) -> bool {
        self.latest == number
    }

    /// The picture on the screen belongs to another file than the wanted one.
    fn is_stale(&self) -> bool {
        let wanted = self.wanted.as_ref().map(|(path, _)| path);
        self.shown.is_some() && self.shown.as_ref() != wanted
    }

    fn loaded(&mut self) {
        self.shown = self.wanted.as_ref().map(|(path, _)| path.clone());
    }

    /// The next state asks again, such as for a file that was not written yet.
    fn failed(&mut self) {
        self.wanted = None;
        self.shown = None;
    }
}

pub struct MediaCard {
    card: gtk::Box,
    cover: gtk::Image,
    title: gtk::Label,
    artist: gtk::Label,
    status: gtk::Box,
    status_icon: gtk::Image,
    status_text: gtk::Label,
    buttons: [(gtk::Box, gtk::Image, Rc<Cell<bool>>); 3],
    volume: VolumeRow,
    slot: Rc<RefCell<CoverSlot>>,
}

impl MediaCard {
    pub fn new(touch: &TouchInput) -> Self {
        let cover = gtk::Image::builder().hexpand(true).build();
        show_no_cover(&cover);
        let frame = gtk::Box::builder()
            .css_classes(["cover"])
            .width_request(COVER)
            .height_request(COVER)
            .overflow(gtk::Overflow::Hidden)
            // The image expands within the frame, not the frame in the header.
            .hexpand(false)
            .build();
        frame.append(&cover);

        let title = line("title");
        let artist = line("artist");
        let status_icon = gtk::Image::builder().pixel_size(12).build();
        let status_text = gtk::Label::new(None);
        let status = gtk::Box::builder().css_classes(["status"]).build();
        status.append(&status_icon);
        status.append(&status_text);
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["texts"])
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        texts.append(&title);
        texts.append(&artist);
        texts.append(&status);

        let header = gtk::Box::builder().css_classes(["header"]).build();
        header.append(&frame);
        header.append(&texts);

        let row = gtk::Box::builder()
            .css_classes(["buttons"])
            .homogeneous(true)
            .build();
        let buttons = [
            (PREVIOUS, MediaCmd::Previous),
            (PLAY, MediaCmd::PlayPause),
            (NEXT, MediaCmd::Next),
        ]
        .map(|(icon, command)| {
            let image = gtk::Image::builder()
                .icon_name(icon)
                .pixel_size(32)
                .hexpand(true)
                .build();
            let button = gtk::Box::builder()
                .css_classes(["media-button"])
                .height_request(BUTTON_HEIGHT)
                .build();
            button.append(&image);
            let enabled = Rc::new(Cell::new(false));
            let supported = enabled.clone();
            touch.add_target(&button, Kind::Key { hold: false }, move |outcome| {
                (outcome == Outcome::Tap && supported.get()).then_some(Command::Media(command))
            });
            row.append(&button);
            (button, image, enabled)
        });

        let volume = VolumeRow::new(touch);
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["media"])
            .build();
        card.append(&header);
        card.append(&row);
        card.append(volume.widget());

        let media = Self {
            card,
            cover,
            title,
            artist,
            status,
            status_icon,
            status_text,
            buttons,
            volume,
            slot: Rc::default(),
        };
        media.show(None);
        media
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.card
    }

    pub fn show_volume(&self, output: Option<Output>) {
        self.volume.show(output);
    }

    pub fn show(&self, state: Option<&MediaState>) {
        let view = View::of(state);
        self.title.set_label(&view.title);
        self.artist.set_label(view.artist);
        self.artist.set_visible(!view.artist.is_empty());
        self.status.set_visible(view.status.is_some());
        if let Some((icon, text)) = view.status {
            self.status_icon.set_icon_name(Some(icon));
            self.status_text.set_label(&text);
        }
        self.buttons[1].1.set_icon_name(Some(view.play));
        for ((button, _, enabled), supported) in self.buttons.iter().zip(view.enabled) {
            enabled.set(supported);
            if supported {
                button.remove_css_class("disabled");
            } else {
                button.add_css_class("disabled");
            }
        }
        self.show_cover(state);
    }

    fn show_cover(&self, state: Option<&MediaState>) {
        let wanted = state.and_then(|s| Some((s.cover.clone()?, s.title.clone())));
        let path = wanted.as_ref().map(|(path, _)| path.clone());
        let change = self.slot.borrow_mut().want(wanted);
        match (change, path) {
            (Change::Load(number), Some(path)) => {
                let size = COVER * self.cover.scale_factor();
                let image = self.cover.clone();
                let loading = async move {
                    let load = move || picture::load(&path, size, Fit::Crop);
                    gio::spawn_blocking(load).await.ok().flatten()
                };
                load_cover(self.slot.clone(), number, loading, move |pixels| {
                    if let Some(pixels) = pixels {
                        image.set_pixel_size(COVER);
                        image.set_paintable(Some(&pixels.texture()));
                    } else {
                        show_no_cover(&image);
                    }
                });
            }
            (Change::Clear, _) => show_no_cover(&self.cover),
            _ => {}
        }
    }
}

/// Brings the result of `loading` to the screen unless a newer cover is wanted
/// by then. `show` gets `None` for the neutral symbol, which also replaces a
/// previous cover that would otherwise stay too long. Runs on the thread's main
/// context.
fn load_cover<T: 'static>(
    slot: Rc<RefCell<CoverSlot>>,
    number: u64,
    loading: impl Future<Output = Option<T>> + 'static,
    show: impl Fn(Option<T>) + 'static,
) {
    let show = Rc::new(show);
    if slot.borrow().is_stale() {
        let (slot, show) = (slot.clone(), show.clone());
        glib::spawn_future_local(async move {
            glib::timeout_future(STALE).await;
            let mut slot = slot.borrow_mut();
            if slot.is_latest(number) && slot.is_stale() {
                slot.shown = None;
                show(None);
            }
        });
    }
    glib::spawn_future_local(async move {
        let picture = loading.await;
        let mut slot = slot.borrow_mut();
        if !slot.is_latest(number) {
            return;
        }
        if picture.is_some() {
            slot.loaded();
        } else {
            slot.failed();
        }
        show(picture);
    });
}

fn show_no_cover(image: &gtk::Image) {
    image.set_pixel_size(40);
    image.set_icon_name(Some(NO_COVER));
}

/// One line of the track, cut off with an ellipsis. Never read as markup.
fn line(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([class])
        .ellipsize(EllipsizeMode::End)
        .single_line_mode(true)
        // Keeps a long text from widening the zone.
        .max_width_chars(1)
        .hexpand(true)
        .xalign(0.0)
        .build()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::i18n::{Language, speak};

    fn state() -> MediaState {
        MediaState {
            title: "Song".to_owned(),
            artist: "Band".to_owned(),
            cover: None,
            playing: true,
            can_play_pause: true,
            can_next: true,
            can_prev: false,
        }
    }

    #[test]
    fn without_a_player_it_says_so_and_all_buttons_are_dimmed() {
        let _german = speak(Language::De);
        let view = View::of(None);
        assert_eq!(view.title, "Keine Wiedergabe");
        assert_eq!(view.artist, "");
        assert_eq!(view.status, None);
        assert_eq!(view.enabled, [false; 3]);
    }

    #[test]
    fn the_state_is_said_with_symbol_and_text() {
        let _german = speak(Language::De);
        let playing = state();
        let view = View::of(Some(&playing));
        assert_eq!((&*view.title, view.artist), ("Song", "Band"));
        assert_eq!(view.status, Some((PLAY, "Läuft".into())));
        assert_eq!(view.play, PAUSE);
        assert_eq!(view.enabled, [false, true, true]);

        let paused = MediaState {
            playing: false,
            ..state()
        };
        let view = View::of(Some(&paused));
        assert_eq!(view.status, Some((PAUSE, "Pausiert".into())));
        assert_eq!(view.play, PLAY);
    }

    #[test]
    fn an_older_cover_does_not_replace_a_newer_one() {
        let wanted = |path: &str, title: &str| Some((PathBuf::from(path), title.to_owned()));
        let mut slot = CoverSlot::default();
        assert_eq!(slot.want(None), Change::Keep);
        let Change::Load(first) = slot.want(wanted("/a", "1")) else {
            panic!("nothing to load");
        };
        assert_eq!(slot.want(wanted("/a", "1")), Change::Keep);
        // The same file may hold the picture of the next track.
        let Change::Load(second) = slot.want(wanted("/a", "2")) else {
            panic!("nothing to load");
        };
        assert!(!slot.is_latest(first));
        assert!(slot.is_latest(second));
        assert_eq!(slot.want(None), Change::Clear);
        assert!(!slot.is_latest(second));
    }

    /// The card's picture as far as [`load_cover`] can tell.
    struct Screen {
        context: glib::MainContext,
        slot: Rc<RefCell<CoverSlot>>,
        /// `None` is the neutral symbol.
        seen: Rc<RefCell<Vec<Option<&'static str>>>>,
    }

    impl Screen {
        fn new() -> Self {
            Self {
                context: glib::MainContext::new(),
                slot: Rc::default(),
                seen: Rc::default(),
            }
        }

        /// The returned sender finishes the loading.
        fn want(&self, path: &str, title: &str) -> async_channel::Sender<Option<&'static str>> {
            let (finish, loaded) = async_channel::bounded(1);
            let wanted = Some((PathBuf::from(path), title.to_owned()));
            let Change::Load(number) = self.slot.borrow_mut().want(wanted) else {
                panic!("nothing to load");
            };
            let (slot, seen) = (self.slot.clone(), self.seen.clone());
            self.context
                .with_thread_default(|| {
                    load_cover(
                        slot,
                        number,
                        async move { loaded.recv().await.unwrap() },
                        move |picture| seen.borrow_mut().push(picture),
                    );
                })
                .unwrap();
            finish
        }

        fn run(&self, time: Duration) {
            let end = std::time::Instant::now() + time;
            while std::time::Instant::now() < end {
                self.context.iteration(false);
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn seen(&self) -> Vec<Option<&'static str>> {
            self.seen.take()
        }

        fn showing(path: &'static str) -> Self {
            let screen = Self::new();
            screen.want(path, "1").try_send(Some(path)).unwrap();
            screen.run(Duration::from_millis(30));
            assert_eq!(screen.seen(), [Some(path)]);
            screen
        }
    }

    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_millis(300);

    #[test]
    fn a_quick_new_cover_replaces_the_old_one_directly() {
        let screen = Screen::showing("/a");
        screen.want("/b", "2").try_send(Some("/b")).unwrap();
        screen.run(LONG);
        assert_eq!(screen.seen(), [Some("/b")]);
    }

    #[test]
    fn a_slow_new_cover_does_not_leave_the_old_one() {
        let screen = Screen::showing("/a");
        let finish = screen.want("/b", "2");
        screen.run(SHORT);
        assert_eq!(screen.seen(), []);
        screen.run(LONG);
        assert_eq!(screen.seen(), [None]);
        finish.try_send(Some("/b")).unwrap();
        screen.run(SHORT);
        assert_eq!(screen.seen(), [Some("/b")]);
    }

    #[test]
    fn another_title_in_the_meantime_does_not_keep_the_old_cover() {
        let screen = Screen::showing("/a");
        let _first = screen.want("/b", "2");
        let _second = screen.want("/b", "3");
        screen.run(LONG);
        assert_eq!(screen.seen().first(), Some(&None));
    }

    /// Every title has its own 150 ms.
    #[test]
    fn the_time_of_an_earlier_title_does_not_count_for_the_next() {
        let screen = Screen::showing("/a");
        let _slow = screen.want("/b", "2");
        screen.run(Duration::from_millis(110));
        let next = screen.want("/c", "3");
        screen.run(Duration::from_millis(80));
        next.try_send(Some("/c")).unwrap();
        screen.run(LONG);
        assert_eq!(screen.seen(), [Some("/c")]);
    }

    #[test]
    fn the_same_path_does_not_flicker() {
        let screen = Screen::showing("/a");
        let _finish = screen.want("/a", "2");
        screen.run(LONG);
        assert_eq!(screen.seen(), []);
    }
}
