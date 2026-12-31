//! The colours of the Noctalia scheme, for the deck and for the settings.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk::{self, RGBA};
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use crate::fl;

/// The file is read once it has been quiet this long, never half written.
const DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq)]
struct Palette {
    background: RGBA,
    foreground: RGBA,
    accent: RGBA,
    alert: RGBA,
}

impl Default for Palette {
    fn default() -> Self {
        let colour = |hex| RGBA::parse(hex).expect("valid colour");
        Self {
            background: colour("#000000"),
            foreground: colour("#c0caf5"),
            accent: colour("#7aa2f7"),
            alert: colour("#f7768e"),
        }
    }
}

impl Palette {
    /// Reads the `@define-color` lines; whatever is missing keeps its default.
    fn parse(css: &str) -> Self {
        let mut palette = Self::default();
        let css = without_comments(css);
        // What follows the last semicolon is not a complete definition.
        let (complete, _) = css.rsplit_once(';').unwrap_or_default();
        for statement in complete.split(';') {
            let Some((_, definition)) = statement.rsplit_once("@define-color") else {
                continue;
            };
            let Some((name, value)) = definition.trim().split_once(char::is_whitespace) else {
                continue;
            };
            let slot = match name {
                "window_bg_color" => &mut palette.background,
                "window_fg_color" => &mut palette.foreground,
                "accent_bg_color" => &mut palette.accent,
                "destructive_bg_color" => &mut palette.alert,
                _ => continue,
            };
            if let Ok(colour) = RGBA::parse(value.trim()) {
                *slot = colour;
            }
        }
        palette
    }

    fn load(path: &Path) -> Self {
        // Not everyone uses Noctalia, so a missing file is nothing special.
        Self::parse(&fs::read_to_string(path).unwrap_or_default())
    }

    fn style(&self, Look { scope, sheet, .. }: Look) -> String {
        format!(
            "{scope} {{ --background: {}; --foreground: {}; --accent: {}; --alert: {}; }}\n{sheet}",
            self.background, self.foreground, self.accent, self.alert
        )
    }
}

fn without_comments(css: &str) -> String {
    let mut parts = css.split("/*");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        text.push_str(part.split_once("*/").map_or("", |(_, rest)| rest));
    }
    text
}

/// A style sheet that is written in the colours of the scheme.
#[derive(Clone, Copy)]
pub struct Look {
    pub sheet: &'static str,
    /// The selector whose variables the colours are.
    pub scope: &'static str,
    /// Above that of the user's own gtk.css, which must not change LedgeDeck.
    pub priority: u32,
}

/// Keeps the style in step with the colour scheme for as long as it lives.
pub struct Theme {
    _monitor: Option<gio::FileMonitor>,
}

impl Theme {
    /// Styles all windows of the display with the colours from `path`.
    pub fn install(display: &gdk::Display, path: PathBuf, look: Look) -> Self {
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(display, &provider, look.priority);
        let palette = Palette::load(&path);
        provider.load_from_string(&palette.style(look));
        let current = RefCell::new(palette);

        let monitor = watch(&path.clone(), move || {
            let palette = Palette::load(&path);
            if current.replace(palette.clone()) != palette {
                provider.load_from_string(&palette.style(look));
            }
        });
        if let Err(error) = &monitor {
            let error = error.to_string();
            tracing::warn!("{}", fl!("theme-not-watched", error = error));
        }
        Self {
            _monitor: monitor.ok(),
        }
    }
}

/// Calls back after every change of the file, including its replacement.
fn watch(path: &Path, changed: impl Fn() + 'static) -> Result<gio::FileMonitor, glib::Error> {
    let monitor = gio::File::for_path(path).monitor_file(
        gio::FileMonitorFlags::WATCH_MOVES,
        None::<&gio::Cancellable>,
    )?;
    let changed = Rc::new(changed);
    let latest = Rc::new(Cell::new(0_u32));
    monitor.connect_changed(move |_, _, _, _| {
        let number = latest.get().wrapping_add(1);
        latest.set(number);
        let (changed, latest) = (changed.clone(), latest.clone());
        glib::timeout_add_local_once(DEBOUNCE, move || {
            if latest.get() == number {
                changed();
            }
        });
    });
    Ok(monitor)
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use super::*;

    fn colour(text: &str) -> RGBA {
        RGBA::parse(text).unwrap()
    }

    #[test]
    fn colours_come_from_the_scheme() {
        let palette = Palette::parse(
            "/* @define-color window_bg_color #111111; */\n\
             @import url(\"other.css\");\n\
             @define-color accent_bg_color #010203;\n\
             :root { --window-bg-color: #222222; }\n\
             @define-color window_bg_color #070809;\n\
             @define-color window_fg_color   rgb(10, 11, 12) ;\n\
             @define-color destructive_bg_color #0d0e0f;",
        );
        assert_eq!(palette.accent, colour("#010203"));
        assert_eq!(palette.background, colour("#070809"));
        assert_eq!(palette.foreground, colour("#0a0b0c"));
        assert_eq!(palette.alert, colour("#0d0e0f"));
    }

    #[test]
    fn each_missing_or_broken_colour_falls_back_on_its_own() {
        let palette = Palette::parse(
            "@define-color accent_bg_color #zzz;\n\
             @define-color window_fg_color @other;\n\
             @define-color destructive_bg_color #010203;\n\
             @define-color window_bg_color",
        );
        let expected = Palette {
            alert: colour("#010203"),
            ..Palette::default()
        };
        assert_eq!(palette, expected);
        assert_eq!(Palette::parse(""), Palette::default());
    }

    #[test]
    fn the_defaults_are_those_of_the_plan() {
        let palette = Palette::default();
        assert_eq!(palette.background, colour("#000000"));
        assert_eq!(palette.foreground, colour("#c0caf5"));
        assert_eq!(palette.accent, colour("#7aa2f7"));
        assert_eq!(palette.alert, colour("#f7768e"));
    }

    #[test]
    fn the_last_definition_counts() {
        let palette = Palette::parse(
            "@define-color accent_bg_color #010203;@define-color accent_bg_color #040506;",
        );
        assert_eq!(palette.accent, colour("#040506"));
    }

    #[test]
    fn a_replaced_or_rewritten_file_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("noctalia.css");
        fs::write(&path, "old").unwrap();
        let context = glib::MainContext::default();
        let _guard = context.acquire().unwrap();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (log, file) = (seen.clone(), path.clone());
        let _monitor = watch(&path, move || {
            log.borrow_mut().push(fs::read_to_string(&file).unwrap());
        })
        .unwrap();
        let wait_for = |text: &str| {
            let end = Instant::now() + Duration::from_secs(10);
            while seen.borrow().last().map(String::as_str) != Some(text) {
                assert!(Instant::now() < end, "{text}: {seen:?}");
                context.iteration(false);
                thread::sleep(Duration::from_millis(5));
            }
        };

        let new = dir.path().join("new");
        fs::write(&new, "renamed").unwrap();
        fs::rename(&new, &path).unwrap();
        wait_for("renamed");
        fs::write(&path, "rewritten").unwrap();
        wait_for("rewritten");
        fs::write(&new, "renamed again").unwrap();
        fs::rename(&new, &path).unwrap();
        wait_for("renamed again");
    }
}
