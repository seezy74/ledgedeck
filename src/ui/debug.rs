//! Switches for screenshots and offscreen tests. Release builds ignore them.

use std::env;

fn value(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        env::var(name).ok()
    } else {
        None
    }
}

/// Ordinary windows on any display instead of layers on the Xeneon Edge.
pub fn plain_windows() -> bool {
    value("LEDGEDECK_DEBUG_PLAIN").is_some()
}

/// Index of the page to start with.
pub fn page() -> Option<usize> {
    value("LEDGEDECK_DEBUG_PAGE")?.parse().ok()
}

/// Index of a key that looks pressed from the start.
pub fn pressed_key() -> Option<usize> {
    value("LEDGEDECK_DEBUG_PRESSED")?.parse().ok()
}
