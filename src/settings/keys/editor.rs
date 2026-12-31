//! What the selected key is called, how it looks and what it does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use libadwaita as adw;

use super::choices::{Description, Kind, set_arguments};
use super::rules::{Place, check_name};
use crate::config::{Config, Key};
use crate::fl;
use crate::settings::area::{Access, Input};
use crate::settings::title::Title;
use crate::ui::symbol::symbol;

/// What the user wants to do with the selected key. Its name goes to the
/// configuration directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    ChooseIcon,
    ChooseAction,
    Hold(bool),
    Duplicate,
    Delete,
}

pub struct Editor {
    root: gtk::Stack,
    name: adw::EntryRow,
    input: Input,
    icon: adw::ActionRow,
    /// In a box of its own, so that it can be replaced.
    symbol: adw::Bin,
    shown_icon: RefCell<Option<String>>,
    theme: gtk::IconTheme,
    action: adw::ActionRow,
    arguments: adw::EntryRow,
    arguments_input: Input,
    problem: gtk::Box,
    reason: gtk::Label,
    hold: adw::SwitchRow,
}

const KEY: &str = "key";
const NOTHING: &str = "nothing";

impl Editor {
    /// `place` always says which key is the selected one.
    pub fn new(
        access: &Access,
        theme: gtk::IconTheme,
        place: Rc<Cell<Place>>,
        handle: impl Fn(Event) + 'static,
    ) -> Self {
        let handle = Rc::new(handle);
        let edit = |edit: fn(&mut Key, &str) -> Result<(), String>| {
            let place = place.clone();
            move |config: &mut Config, text: &str| {
                let place = place.get();
                let page = config.pages.get_mut(place.page);
                let key = page.and_then(|page| page.keys.get_mut(place.key));
                edit(key.ok_or_else(|| fl!("key-none-selected"))?, text)
            }
        };
        let name = adw::EntryRow::builder().title(fl!("key-name")).build();
        let rename = edit(|key, text| {
            key.label = check_name(text)?;
            Ok(())
        });
        let input = Input::new(access, &name, Title::KeyRenamed, rename);

        let symbol = adw::Bin::builder().css_classes(["symbol"]).build();
        let icon = row(&fl!("key-icon"), &fl!("key-icon-change"), {
            let handle = handle.clone();
            move || handle(Event::ChooseIcon)
        });
        icon.add_prefix(&symbol);
        let action = row(&Kind::Program.name(), &fl!("key-action-change"), {
            let handle = handle.clone();
            move || handle(Event::ChooseAction)
        });
        let arguments = adw::EntryRow::builder().title(fl!("key-arguments")).build();
        let argue = edit(|key, text| set_arguments(&mut key.action, text));
        let arguments_input = Input::new(access, &arguments, Title::KeyArguments, argue);
        let hold = adw::SwitchRow::builder()
            .title(fl!("key-hold"))
            .subtitle(fl!("key-hold-hint"))
            .build();
        let changed = handle.clone();
        hold.connect_active_notify(move |hold| changed(Event::Hold(hold.is_active())));

        let reason = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .hexpand(true)
            .build();
        let problem = gtk::Box::builder().css_classes(["problem"]).build();
        let warning = gtk::Image::from_icon_name("dialog-warning-symbolic");
        warning.set_valign(gtk::Align::Start);
        problem.append(&warning);
        problem.append(&reason);

        let button = |label: String, icon: &str, event: Event| {
            let content = adw::ButtonContent::builder()
                .label(label)
                .icon_name(icon)
                .build();
            let button = gtk::Button::builder().child(&content).hexpand(true).build();
            let handle = handle.clone();
            button.connect_clicked(move |_| handle(event));
            button
        };
        let duplicate = button(fl!("key-duplicate"), "edit-copy-symbolic", Event::Duplicate);
        duplicate.set_tooltip_text(Some(&fl!("key-duplicate-shortcut")));
        let delete = button(fl!("button-delete"), "user-trash-symbolic", Event::Delete);
        delete.set_tooltip_text(Some(&fl!("key-delete-shortcut")));
        delete.add_css_class("delete");
        let buttons = gtk::Box::builder()
            .css_classes(["buttons"])
            .homogeneous(true)
            .build();
        buttons.append(&duplicate);
        buttons.append(&delete);

        let key = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["editor"])
            .valign(gtk::Align::Start)
            .build();
        key.append(&list(&[name.upcast_ref(), icon.upcast_ref()]));
        key.append(&list(&[action.upcast_ref(), arguments.upcast_ref()]));
        key.append(&problem);
        key.append(&list(&[hold.upcast_ref()]));
        key.append(&buttons);

        let hint = gtk::Label::builder()
            .label(fl!("key-none"))
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .max_width_chars(28)
            .valign(gtk::Align::Start)
            .build();
        hint.add_css_class("nothing");
        let root = gtk::Stack::new();
        root.add_named(&key, Some(KEY));
        root.add_named(&hint, Some(NOTHING));
        Self {
            root,
            name,
            input,
            icon,
            symbol,
            shown_icon: RefCell::default(),
            theme,
            action,
            arguments,
            arguments_input,
            problem,
            reason,
            hold,
        }
    }

    pub fn widget(&self) -> &gtk::Stack {
        &self.root
    }

    /// `None` if no key is selected.
    pub fn show(&self, key: Option<(&Key, &Description)>) {
        let Some((key, description)) = key else {
            // Nothing invalid may be left where nobody sees it.
            self.input.show("");
            self.arguments_input.show("");
            self.root.set_visible_child_name(NOTHING);
            return;
        };
        self.input.show(&key.label);
        if self.shown_icon.borrow().as_ref() != Some(&key.icon) {
            self.symbol.set_child(Some(&symbol(&key.icon, &self.theme)));
            self.shown_icon.replace(Some(key.icon.clone()));
        }
        // Only the name of a file; the path does not fit.
        let icon = key.icon.rsplit('/').next().unwrap_or(&key.icon);
        self.icon.set_subtitle(icon);
        self.action.set_title(&description.kind.name());
        self.action.set_subtitle(&description.name);
        let detail = description.detail.as_ref().unwrap_or(&description.name);
        self.action.set_tooltip_text(Some(detail));
        let arguments = description.arguments.as_deref();
        self.arguments_input.show(arguments.unwrap_or_default());
        self.arguments.set_visible(arguments.is_some());
        self.problem.set_visible(description.problem.is_some());
        if let Some(problem) = &description.problem {
            let advice = &description.advice;
            self.reason.set_label(&format!("{problem} {advice}"));
        }
        self.hold.set_active(key.hold);
        self.root.set_visible_child_name(KEY);
    }

    pub fn has_focus(&self) -> bool {
        self.root.focus_child().is_some()
    }

    pub fn focus_name(&self) {
        self.name.grab_focus();
    }
}

fn list(rows: &[&gtk::Widget]) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    for row in rows {
        list.append(*row);
    }
    list
}

/// A row that shows a value and opens a dialog to change it.
fn row(title: &str, action: &str, open: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle_lines(2)
        .use_markup(false)
        .activatable(true)
        .css_classes(["property"])
        .build();
    row.upcast_ref::<gtk::Widget>()
        .update_property(&[Property::Description(action)]);
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.connect_activated(move |_| open());
    row
}
