//! The dialog with the latest messages of the deck.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use libadwaita as adw;

use super::programs::Programs;
use crate::fl;

/// Shows the log as it is now.
pub fn open(parent: &impl IsA<gtk::Widget>, programs: Rc<Programs>) {
    let text = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        // The rest of a long message stands further to the right.
        .indent(-24)
        .css_classes(["log"])
        .build();
    text.update_property(&[gtk::accessible::Property::Label(&fl!("deck-log-label"))]);
    let scroller = gtk::ScrolledWindow::builder().child(&text).build();
    let loading = adw::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let message = adw::StatusPage::builder().css_classes(["compact"]).build();
    let pages = gtk::Stack::builder().vexpand(true).build();
    pages.add_child(&loading);
    pages.add_child(&scroller);
    pages.add_child(&message);

    let copy = gtk::Button::builder()
        .label(fl!("button-copy"))
        .sensitive(false)
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&pages));
    let header = adw::HeaderBar::new();
    header.pack_start(&copy);
    let view = adw::ToolbarView::builder().content(&toasts).build();
    view.add_top_bar(&header);
    let dialog = adw::Dialog::builder()
        .title(fl!("deck-log"))
        .content_width(880)
        .content_height(560)
        .child(&view)
        .build();

    let buffer = text.buffer();
    copy.connect_clicked(move |button| {
        let (start, end) = buffer.bounds();
        button
            .clipboard()
            .set_text(&buffer.text(&start, &end, false));
        toasts.add_toast(adw::Toast::new(&fl!("deck-log-copied")));
    });

    dialog.present(Some(parent));
    glib::spawn_future_local(async move {
        let (icon, title, reason) = match programs.log().await {
            Ok(log) if !log.is_empty() => {
                text.buffer().set_text(&log);
                pages.set_visible_child(&scroller);
                copy.set_sensitive(true);
                text.grab_focus();
                show_end(&text);
                return;
            }
            Ok(_) => (
                "text-x-generic-symbolic",
                fl!("deck-log-empty"),
                fl!("deck-log-empty-hint"),
            ),
            Err(reason) => (
                "dialog-warning-symbolic",
                fl!("deck-log-unreadable"),
                reason,
            ),
        };
        message.set_icon_name(Some(icon));
        message.set_title(&title);
        message.set_description(Some(&glib::markup_escape_text(&reason)));
        pages.set_visible_child(&message);
    });
}

/// What has happened last is what matters. The heights of the lines are known
/// only bit by bit, but this waits for them.
fn show_end(text: &gtk::TextView) {
    let buffer = text.buffer();
    buffer.place_cursor(&buffer.end_iter());
    let text = text.clone();
    glib::idle_add_local_once(move || {
        text.scroll_to_mark(&text.buffer().get_insert(), 0.0, true, 0.0, 1.0);
    });
}
