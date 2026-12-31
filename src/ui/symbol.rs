//! The symbol of a key, on the deck and in the settings.

use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

use super::picture;

/// Shown for an icon that the theme does not know or that cannot be read.
pub const UNKNOWN: &str = "view-app-grid-symbolic";
/// Edge length for pictures from files: 64 logical pixels on a screen with a
/// scale of up to 2.
const PIXELS: i32 = 128;
/// So long there may be nothing at all in the place of a picture.
const PATIENCE: Duration = Duration::from_secs(3);

/// What the `icon` of a key means.
#[derive(Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    /// One or two characters, drawn as they are.
    Glyph,
    /// An absolute path to a picture.
    File(&'a Path),
    /// A name in the icon theme.
    Name,
}

impl<'a> Kind<'a> {
    pub fn of(icon: &'a str) -> Self {
        if (1..=2).contains(&icon.chars().count()) {
            Self::Glyph
        } else if icon.starts_with('/') {
            Self::File(Path::new(icon))
        } else {
            Self::Name
        }
    }
}

/// A label with the class `glyph` or an image, with the class `symbolic` if it
/// takes the colour of the text. The size is a matter of the style.
pub fn symbol(icon: &str, theme: &gtk::IconTheme) -> gtk::Widget {
    match Kind::of(icon) {
        Kind::Glyph => {
            let glyph = gtk::Label::new(Some(icon));
            glyph.add_css_class("glyph");
            glyph.upcast()
        }
        Kind::File(path) => {
            let image = gtk::Image::new();
            show_file(&image, path.to_owned());
            image.upcast()
        }
        Kind::Name => {
            let image = gtk::Image::new();
            let is_known = theme.has_icon(icon);
            show_name(&image, if is_known { icon } else { UNKNOWN });
            image.upcast()
        }
    }
}

fn show_name(image: &gtk::Image, name: &str) {
    image.set_icon_name(Some(name));
    if name.ends_with("-symbolic") {
        image.add_css_class("symbolic");
    }
}

/// Shows the picture as soon as it has been read. If that takes long, there is the
/// neutral symbol until then.
fn show_file(image: &gtk::Image, path: PathBuf) {
    let shown = image.downgrade();
    let loading = glib::spawn_future_local(async move {
        let show = |pixels: Option<picture::Pixels>| {
            let Some(image) = shown.upgrade() else {
                return;
            };
            if let Some(pixels) = pixels {
                image.remove_css_class("symbolic");
                image.set_paintable(Some(&pixels.texture()));
            } else {
                show_name(&image, UNKNOWN);
            }
        };
        let mut picture = pin!(picture::load_icon(path, PIXELS));
        match glib::future_with_timeout(PATIENCE, picture.as_mut()).await {
            Ok(pixels) => show(pixels),
            Err(_) => {
                show(None);
                show(picture.await);
            }
        }
    });
    // Nobody may be left waiting for a drive that hangs.
    image.connect_destroy(move |_| loading.abort());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_characters_a_file_or_a_name() {
        for glyph in ["1", "10", "G", "Ü", "🎮", "/", "/a"] {
            assert_eq!(Kind::of(glyph), Kind::Glyph, "{glyph}");
        }
        let path = "/home/u/Mein Spiel/icon.png";
        assert_eq!(Kind::of(path), Kind::File(Path::new(path)));
        for name in ["steam", "./icon.png", "~/icon.png", ""] {
            assert_eq!(Kind::of(name), Kind::Name, "{name}");
        }
    }
}
