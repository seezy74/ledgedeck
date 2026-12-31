//! A text to type in a dialog, with a button that takes it.

use std::rc::Rc;

use gtk::accessible::Property;
use gtk::prelude::*;

use crate::fl;

/// A text that becomes a value with Enter or a button. While it is not a valid
/// one, it is marked and says why.
pub struct Field {
    /// The entry and the button.
    pub row: gtk::Box,
    pub entry: gtk::Entry,
    pub apply: gtk::Button,
    pub reason: gtk::Label,
}

impl Field {
    /// `read` says what the text means or what is wrong with it.
    pub fn new<T: 'static>(
        name: &str,
        text: &str,
        read: impl Fn(&str) -> Result<T, String> + 'static,
        done: impl Fn(T) + 'static,
    ) -> Self {
        let entry = gtk::Entry::builder().text(text).hexpand(true).build();
        entry.update_property(&[Property::Label(name)]);
        let apply = gtk::Button::builder()
            .label(fl!("button-apply"))
            .css_classes(["suggested-action"])
            .build();
        let row = gtk::Box::builder().css_classes(["field"]).build();
        row.append(&entry);
        row.append(&apply);
        let reason = gtk::Label::builder()
            .css_classes(["reason"])
            .xalign(0.0)
            .wrap(true)
            .build();

        let read = Rc::new(read);
        let check = {
            let (read, reason, apply) = (read.clone(), reason.clone(), apply.clone());
            move |entry: &gtk::Entry| {
                let text = entry.text();
                let result = read(&text);
                apply.set_sensitive(result.is_ok());
                // Nothing typed yet is no mistake.
                let error = result.err().filter(|_| !text.trim().is_empty());
                reason.set_label(error.as_deref().unwrap_or_default());
                reason.set_visible(error.is_some());
                let state = if let Some(error) = &error {
                    entry.add_css_class("error");
                    entry.update_property(&[Property::Description(error)]);
                    gtk::AccessibleInvalidState::True
                } else {
                    entry.remove_css_class("error");
                    entry.reset_property(gtk::AccessibleProperty::Description);
                    gtk::AccessibleInvalidState::False
                };
                entry.update_state(&[gtk::accessible::State::Invalid(state)]);
            }
        };
        check(&entry);
        entry.connect_changed(check);
        let take = {
            let entry = entry.clone();
            move || {
                if let Ok(value) = read(&entry.text()) {
                    done(value);
                }
            }
        };
        let take = Rc::new(take);
        let (entered, clicked) = (take.clone(), take);
        entry.connect_activate(move |_| entered());
        apply.connect_clicked(move |_| clicked());
        Self {
            row,
            entry,
            apply,
            reason,
        }
    }
}
