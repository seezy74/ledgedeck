//! What an area of the settings window has to do with the rest of it.
//!
//! An area is a struct with its widgets that implements [`Area`]. The window
//! builds it from its entry in the table in [`window`](super::window), a function
//! `fn(Access) -> Rc<dyn Area>`, and shows its title itself.
//!
//! - The configuration exists only in the store. An area shows it in
//!   [`Area::refresh`] and changes it with [`Access::change`].
//! - A text field for one of its values is an [`Input`].
//! - After something has been deleted, [`Access::toast_undo`] offers it back.
//!
//! Undo, writing, conflicts and broken files are none of its business.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::accessible::Property;
use gtk::prelude::*;
use libadwaita as adw;

use super::session::{Session, Update};
use super::title::Title;
use crate::config::{Config, SessionBackup};
use crate::fl;

pub trait Area {
    /// Everything below the title.
    fn widget(&self) -> gtk::Widget;

    /// Shows this configuration. Called once before the area is visible, as soon
    /// as the file is valid, and after every change, including those by the area
    /// itself. There may be other pages, keys and devices than before.
    fn refresh(&self, config: &Config);
}

/// Gets the address of a new login.
type HomeListener = Box<dyn Fn(&str)>;

/// The part of the window that the areas may use. Copies are the same access.
#[derive(Clone)]
pub struct Access(Rc<Shared>);

struct Shared {
    session: Rc<Session>,
    toasts: adw::ToastOverlay,
    /// The offer to undo a step, and which one.
    offer: RefCell<Option<(adw::Toast, u64)>>,
    refresh: Cell<Refresh>,
    /// What somebody was typing into and is gone, until the user has been told.
    gone: RefCell<Option<String>>,
    inputs: RefCell<Vec<Weak<Field>>>,
    login: Cell<LoginState>,
    home_logins: RefCell<Vec<HomeListener>>,
}

/// How long after a login the change of the file may arrive that belongs to it.
const LOGIN_ARRIVES: Duration = Duration::from_secs(2);

/// Logins write into the file themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginState {
    None,
    Running,
    Stored(Instant),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refresh {
    No,
    /// After a change by the user, who may be typing something else.
    Edited,
    /// Everything shows what the configuration says.
    Replaced,
    /// The same, but nobody here has asked for it: the file has changed.
    Reloaded,
}

impl Access {
    pub(super) fn new(session: Rc<Session>, toasts: adw::ToastOverlay) -> Self {
        Self(Rc::new(Shared {
            session,
            toasts,
            offer: RefCell::default(),
            refresh: Cell::new(Refresh::No),
            gone: RefCell::default(),
            inputs: RefCell::default(),
            login: Cell::new(LoginState::None),
            home_logins: RefCell::default(),
        }))
    }

    /// The configuration as the window shows it.
    pub fn config(&self) -> Config {
        self.0.session.store().current().clone()
    }

    /// Changes the configuration. The title names the step for undo and redo; quick
    /// changes of the same field with the same title are one step. If the result is
    /// not valid, nothing changes and the user is told why.
    ///
    /// Does nothing during a refresh, so a widget may report what it was given.
    pub fn change(&self, title: Title, change: impl FnOnce(&mut Config)) -> bool {
        if self.is_refreshing() {
            return true;
        }
        let result = self.0.session.change(title, change);
        if let Err(error) = &result {
            self.toast(&error.reason);
        }
        result.is_ok()
    }

    /// Where the configuration is.
    pub fn path(&self) -> PathBuf {
        self.0.session.path().to_owned()
    }

    /// For what writes into the file itself, such as a login.
    pub fn backup(&self) -> SessionBackup {
        self.0.session.store().backup()
    }

    /// Writes what is not written yet. An error says why it is not in the file.
    pub async fn finish(&self) -> Result<(), String> {
        self.0.session.finish().await
    }

    /// From now on a login may write into the file, after a [`finish`](Self::finish).
    pub fn begin_login(&self) {
        self.0.login.set(LoginState::Running);
    }

    /// The login is stored. For Home Assistant with its address.
    pub fn end_login(&self, home: Option<&str>) {
        self.0.login.set(LoginState::Stored(Instant::now()));
        if let Some(address) = home {
            for listener in &*self.0.home_logins.borrow() {
                listener(address);
            }
        }
    }

    /// Calls back whenever there is a new login for Home Assistant. The
    /// configuration may still have the previous address then.
    pub fn listen_for_home_login(&self, listener: impl Fn(&str) + 'static) {
        self.0.home_logins.borrow_mut().push(Box::new(listener));
    }

    /// The login is over and has changed nothing.
    pub fn cancel_login(&self) {
        self.0.login.set(LoginState::None);
    }

    /// Whether a change of the file is probably that of a login in this window.
    pub(super) fn is_from_login(&self) -> bool {
        match self.0.login.get() {
            LoginState::None => false,
            LoginState::Running => true,
            LoginState::Stored(at) => at.elapsed() < LOGIN_ARRIVES,
        }
    }

    /// Says something for a few seconds.
    pub fn toast(&self, text: &str) {
        self.0.toasts.add_toast(toast(text));
    }

    /// The same with a button that undoes the step just made, such as after
    /// deleting something. It is gone as soon as that is not the last step.
    pub fn toast_undo(&self, text: &str) {
        let toast = toast(text);
        let step = self.0.session.store().last_step();
        if let Some(step) = step {
            toast.set_button_label(Some(&fl!("undo-button")));
            // Not the action of the window: that is for invalid text first.
            let session = self.0.session.clone();
            toast.connect_button_clicked(move |_| {
                let last = session.store().last_step();
                if last == Some(step) {
                    session.undo();
                }
            });
            self.0.offer.replace(Some((toast.clone(), step)));
        }
        self.0.toasts.add_toast(toast);
    }

    /// Takes the offer back if it is no longer for the last step.
    pub(super) fn check_offer(&self) {
        let last = self.0.session.store().last_step();
        let is_old = |offer: &mut (adw::Toast, u64)| Some(offer.1) != last;
        // Not borrowed any more while the toast tells others that it is gone.
        let old = self.0.offer.borrow_mut().take_if(is_old);
        if let Some((toast, _)) = old {
            toast.dismiss();
        }
    }

    /// Lets the areas show another configuration.
    pub(super) fn refresh(&self, update: &Update, areas: &[Rc<dyn Area>]) {
        let config = self.config();
        self.0.refresh.set(match update {
            Update::Edited => Refresh::Edited,
            Update::Reloaded | Update::NewLogin | Update::BackupRestored => Refresh::Reloaded,
            _ => Refresh::Replaced,
        });
        for area in areas {
            area.refresh(&config);
        }
        self.0.refresh.set(Refresh::No);
    }

    fn is_refreshing(&self) -> bool {
        self.0.refresh.get() != Refresh::No
    }

    /// For a refresh in which the thing is gone that the user is naming, in a field
    /// below `area`. The next keys are still meant for that field. If the file has
    /// changed outside, they must do nothing: neither rename nor delete whatever
    /// comes next. `text` tells the user. `false` if the user has asked for the
    /// change, such as with undo.
    pub fn leave_gone(&self, area: &impl IsA<gtk::Widget>, text: String) -> bool {
        if self.0.refresh.get() != Refresh::Reloaded {
            return false;
        }
        if let Some(window) = area.root().and_downcast::<gtk::Window>() {
            gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
        }
        self.0.gone.replace(Some(text));
        true
    }

    /// The sentence of [`leave_gone`](Self::leave_gone), once.
    pub(super) fn take_gone(&self) -> Option<String> {
        self.0.gone.take()
    }

    /// Whether the refresh comes from what is being typed into an [`Input`]. Then
    /// everything is where it was, even if it looks different.
    pub fn is_typing(&self) -> bool {
        let inputs = self.0.inputs.borrow();
        let mut existing = inputs.iter().filter_map(Weak::upgrade);
        existing.any(|input| input.is_typing.get())
    }

    fn invalid_inputs(&self) -> Vec<Rc<Field>> {
        let inputs = self.0.inputs.borrow();
        let existing = inputs.iter().filter_map(Weak::upgrade);
        existing.filter(|input| input.is_invalid.get()).collect()
    }

    /// Whether some text on the screen is not in the configuration.
    pub(super) fn has_invalid_input(&self) -> bool {
        !self.invalid_inputs().is_empty()
    }

    /// Shows the last valid text again. `false` if there was nothing to do.
    pub(super) fn drop_invalid_input(&self) -> bool {
        let inputs = self.invalid_inputs();
        for input in &inputs {
            let valid = input.shown.borrow().clone();
            input.show(&valid);
        }
        !inputs.is_empty()
    }
}

fn toast(text: &str) -> adw::Toast {
    adw::Toast::builder().title(text).use_markup(false).build()
}

/// A text field for one value of the configuration. What is typed goes there at
/// once. If it is not valid, it stays in the field with a mark and the reason as
/// its tooltip, and the configuration keeps the last valid value.
pub struct Input(Rc<Field>);

struct Field {
    access: Access,
    entry: gtk::Editable,
    /// What the configuration has.
    shown: RefCell<String>,
    is_invalid: Cell<bool>,
    /// The text comes from the configuration.
    is_showing: Cell<bool>,
    /// The configuration comes from the text.
    is_typing: Cell<bool>,
}

impl Input {
    /// For a `gtk::Entry`, an `adw::EntryRow` or a `gtk::Text`. `edit` enters the
    /// text into the configuration, or says why that is not possible. The rules
    /// of the file are checked after that.
    pub fn new(
        access: &Access,
        entry: &impl IsA<gtk::Editable>,
        title: Title,
        edit: impl Fn(&mut Config, &str) -> Result<(), String> + 'static,
    ) -> Self {
        let entry = entry.clone().upcast::<gtk::Editable>();
        // The history of the window takes care of that.
        entry.set_enable_undo(false);
        let field = Rc::new(Field {
            access: access.clone(),
            shown: RefCell::new(entry.text().into()),
            entry,
            is_invalid: Cell::new(false),
            is_showing: Cell::new(false),
            is_typing: Cell::new(false),
        });
        let mut inputs = access.0.inputs.borrow_mut();
        inputs.retain(|input| input.strong_count() > 0);
        inputs.push(Rc::downgrade(&field));
        drop(inputs);

        let typed = Rc::downgrade(&field);
        field.entry.connect_changed(move |entry| {
            if let Some(field) = typed.upgrade()
                && !field.is_showing.get()
            {
                field.enter(title.clone(), &entry.text(), &edit);
            }
        });
        Self(field)
    }

    /// Shows what the configuration has, for [`Area::refresh`] and when the field
    /// is now for something else. Does not disturb the user while typing.
    pub fn show(&self, text: &str) {
        self.0.show(text);
    }
}

impl Field {
    fn enter(
        &self,
        title: Title,
        text: &str,
        edit: &impl Fn(&mut Config, &str) -> Result<(), String>,
    ) {
        let mut config = self.access.config();
        let result = edit(&mut config, text).and_then(|()| {
            self.is_typing.set(true);
            let result = self.access.0.session.change(title, |old| *old = config);
            self.is_typing.set(false);
            result.map_err(|error| error.reason)
        });
        self.mark(result.err());
    }

    fn show(&self, text: &str) {
        let is_same = self.shown.replace(text.to_owned()) == text;
        let stays =
            is_same && self.is_invalid.get() && self.access.0.refresh.get() == Refresh::Edited;
        if self.is_typing.get() || stays {
            return;
        }
        if self.entry.text() != text {
            self.is_showing.set(true);
            self.entry.set_text(text);
            // Where the user goes on typing.
            self.entry.set_position(-1);
            self.is_showing.set(false);
        }
        self.mark(None);
    }

    fn mark(&self, reason: Option<String>) {
        let is_invalid = reason.is_some();
        let widget = self.entry.upcast_ref::<gtk::Widget>();
        widget.set_tooltip_text(reason.as_deref());
        let was_invalid = self.is_invalid.replace(is_invalid);
        if is_invalid {
            let reason = reason.unwrap_or_default();
            widget.update_property(&[Property::Description(&reason)]);
        }
        if was_invalid == is_invalid {
            return;
        }
        let state = if is_invalid {
            widget.add_css_class("error");
            gtk::AccessibleInvalidState::True
        } else {
            widget.remove_css_class("error");
            widget.reset_property(gtk::AccessibleProperty::Description);
            gtk::AccessibleInvalidState::False
        };
        widget.update_state(&[gtk::accessible::State::Invalid(state)]);
        // Undo is for this text now, or no longer.
        self.access.0.session.tell(Update::Status);
    }
}

/// Whether the text field with the focus has a history of its own, such as a
/// search field.
pub(super) fn undoes_itself(focus: Option<gtk::Widget>) -> bool {
    let text = focus.and_downcast::<gtk::Text>();
    text.is_some_and(|text| text.enables_undo())
}
