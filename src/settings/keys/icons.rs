//! The dialog for the symbol of a key: all icons of the theme, or one or two
//! characters.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, glib};
use libadwaita as adw;

use super::apps::Apps;
use super::field::Field;
use crate::fl;
use crate::settings::search::{fit, fold};
use crate::ui::symbol::{Kind, symbol};

/// The icon theme of the deck. That of the display has a few icons more here,
/// which libadwaita brings along and the deck would not find.
pub fn theme() -> gtk::IconTheme {
    let theme = gtk::IconTheme::new();
    if let Some(settings) = gtk::Settings::default() {
        settings
            .bind_property("gtk-icon-theme-name", &theme, "theme-name")
            .sync_create()
            .build();
    }
    theme
}

/// An icon to choose.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// What goes to the configuration.
    icon: String,
    /// What it is called: the icon itself or the program that has it.
    name: String,
    folded: String,
    folded_name: String,
}

impl Entry {
    fn new(icon: &str, name: &str) -> Self {
        Self {
            icon: icon.to_owned(),
            name: name.to_owned(),
            // The words of an icon's name are separated in different ways.
            folded: fold(&icon.replace(['-', '_', '.', '/'], " ")),
            folded_name: fold(name),
        }
    }
}

/// The icons of the theme in one colour, and those of the programs.
#[derive(Debug, Default)]
struct Icons {
    symbolic: Vec<Entry>,
    /// First the ones of installed programs, then everything else with colours.
    coloured: Vec<Entry>,
}

impl Icons {
    fn new(mut names: Vec<String>, apps: &Apps) -> Self {
        names.sort_unstable();
        names.dedup();
        let mut icons = Self::default();
        for app in apps.shown() {
            let Some(icon) = &app.icon else {
                continue;
            };
            let is_there = names.binary_search(icon).is_ok()
                || matches!(Kind::of(icon), Kind::File(path) if path.exists());
            let is_new = icons.coloured.iter().all(|entry| entry.icon != *icon);
            if is_there && is_new && !is_symbolic(icon) {
                icons.coloured.push(Entry::new(icon, &app.name));
            }
        }
        let count = icons.coloured.len();
        for name in &names {
            if is_symbolic(name) {
                let short = name.trim_end_matches("-symbolic");
                icons.symbolic.push(Entry::new(name, short));
            } else if icons.coloured[..count]
                .iter()
                .all(|entry| entry.icon != *name)
            {
                icons.coloured.push(Entry::new(name, name));
            }
        }
        icons
    }

    fn search(&self, is_symbolic: bool, query: &str) -> Vec<&Entry> {
        let entries = if is_symbolic {
            &self.symbolic
        } else {
            &self.coloured
        };
        let query = fold(&query.replace(['-', '_', '.', '/'], " "));
        let mut found: Vec<_> = entries
            .iter()
            .filter_map(|entry| Some((fit(&query, &entry.folded_name, &entry.folded)?, entry)))
            .collect();
        found.sort_by_key(|(fit, _)| *fit);
        found.into_iter().map(|(_, entry)| entry).collect()
    }
}

fn is_symbolic(name: &str) -> bool {
    name.ends_with("-symbolic")
}

/// One or two characters as the symbol of a key.
fn characters(text: &str) -> Result<String, String> {
    let text = text.trim();
    match Kind::of(text) {
        Kind::Glyph => Ok(text.to_owned()),
        _ if text.is_empty() => Err(fl!("icon-characters-missing")),
        _ => Err(fl!("icon-characters-too-many")),
    }
}

const SYMBOLIC: &str = "symbolic";
const COLOURED: &str = "coloured";

/// Lets the user choose another icon than `before`.
pub fn choose(
    parent: &impl IsA<gtk::Widget>,
    apps: &Apps,
    theme: &gtk::IconTheme,
    before: &str,
    done: impl Fn(String) + 'static,
) {
    let dialog = adw::Dialog::builder()
        .title(fl!("icon-choose"))
        .content_width(720)
        .content_height(560)
        .build();
    let weak = dialog.downgrade();
    let done = Rc::new(move |icon: String| {
        done(icon);
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    let names = theme.icon_names().iter().map(ToString::to_string).collect();
    let icons = Rc::new(Icons::new(names, apps));

    let search = gtk::SearchEntry::builder()
        .placeholder_text(fl!("icon-search"))
        .css_classes(["large"])
        .hexpand(true)
        .search_delay(0)
        .build();
    let groups = adw::ToggleGroup::builder()
        .valign(gtk::Align::Center)
        .build();
    for (name, label) in [
        (SYMBOLIC, fl!("icon-plain")),
        (COLOURED, fl!("icon-programs")),
    ] {
        groups.add(adw::Toggle::builder().name(name).label(label).build());
    }
    let is_coloured = Kind::of(before) != Kind::Glyph && !is_symbolic(before);
    groups.set_active_name(Some(if is_coloured { COLOURED } else { SYMBOLIC }));
    let top = gtk::Box::builder().css_classes(["field"]).build();
    top.append(&search);
    top.append(&groups);

    let found: Rc<RefCell<Vec<Entry>>> = Rc::default();
    let model = gtk::StringList::new(&[]);
    let selection = gtk::SingleSelection::new(Some(model.clone()));
    let grid = gtk::GridView::builder()
        .model(&selection)
        .factory(&factory(theme, &found))
        .min_columns(6)
        .max_columns(12)
        .single_click_activate(true)
        .tab_behavior(gtk::ListTabBehavior::Item)
        .css_classes(["icons"])
        .build();
    grid.update_property(&[Property::Label(&fl!("icon-list"))]);
    let scroller = gtk::ScrolledWindow::builder()
        .child(&grid)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let nothing = adw::StatusPage::builder()
        .icon_name("edit-find-symbolic")
        .title(fl!("icon-none"))
        .description(fl!("icon-none-hint"))
        .css_classes(["compact"])
        .build();
    let results = gtk::Stack::builder().vexpand(true).build();
    results.add_child(&scroller);
    results.add_child(&nothing);

    let show = {
        let (search, groups, found) = (search.clone(), groups.clone(), found.clone());
        let (results, scroller) = (results.clone(), scroller.clone());
        Rc::new(move || {
            let is_symbolic = groups.active_name().as_deref() == Some(SYMBOLIC);
            let entries = icons.search(is_symbolic, &search.text());
            let new: Vec<Entry> = entries.into_iter().cloned().collect();
            if *found.borrow() == new {
                return;
            }
            let names: Vec<_> = new.iter().map(|entry| entry.icon.clone()).collect();
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            let old = model.n_items();
            let is_empty = names.is_empty();
            found.replace(new);
            // Only the cells that can be seen are ever filled.
            model.splice(0, old, &names);
            if is_empty {
                results.set_visible_child(&nothing);
            } else {
                results.set_visible_child(&scroller);
            }
        })
    };
    show();
    let position = found.borrow().iter().position(|entry| entry.icon == before);
    if let Some(position) = position {
        let position = position as u32;
        selection.set_selected(position);
        // Only then it has a place to scroll to.
        grid.connect_map(move |grid| {
            let grid = grid.clone();
            glib::idle_add_local_once(move || {
                grid.scroll_to(position, gtk::ListScrollFlags::SELECT, None);
            });
        });
    }
    let changed = show.clone();
    let shown = grid.clone();
    search.connect_search_changed(move |_| {
        changed();
        to_start(&shown);
    });
    let shown = grid.clone();
    groups.connect_active_name_notify(move |_| {
        show();
        to_start(&shown);
    });

    let take = {
        let done = done.clone();
        move |position: u32| {
            let entry = found.borrow().get(position as usize).cloned();
            if let Some(entry) = entry {
                done(entry.icon);
            }
        }
    };
    let take = Rc::new(take);
    let (clicked, entered) = (take.clone(), take);
    grid.connect_activate(move |_, position| clicked(position));
    search.connect_activate(move |_| entered(selection.selected()));
    let weak = dialog.downgrade();
    search.connect_stop_search(move |_| {
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let below = grid.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if matches!(key, gdk::Key::Down | gdk::Key::KP_Down) {
            below.grab_focus();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    search.add_controller(keys);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["programs"])
        .build();
    content.append(&top);
    content.append(&results);
    let view = adw::ToolbarView::builder().content(&content).build();
    view.add_top_bar(&adw::HeaderBar::new());
    view.add_bottom_bar(&text_field(before, move |text| done(text)));
    view.set_bottom_bar_style(adw::ToolbarStyle::RaisedBorder);
    dialog.set_child(Some(&view));
    dialog.set_focus(Some(&search));
    dialog.present(Some(parent));
}

fn to_start(grid: &gtk::GridView) {
    if grid.model().is_some_and(|model| model.n_items() > 0) {
        grid.scroll_to(0, gtk::ListScrollFlags::SELECT, None);
    }
}

fn factory(theme: &gtk::IconTheme, found: &Rc<RefCell<Vec<Entry>>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            let cell = adw::Bin::builder().css_classes(["icon"]).build();
            item.set_child(Some(&cell));
        }
    });
    let (theme, found) = (theme.clone(), found.clone());
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let found = found.borrow();
        let entry = found.get(item.position() as usize);
        let cell = item.child().and_downcast::<adw::Bin>();
        if let (Some(entry), Some(cell)) = (entry, cell) {
            cell.set_child(Some(&symbol(&entry.icon, &theme)));
            cell.set_tooltip_text(Some(&entry.name));
            item.set_accessible_label(&entry.name);
        }
    });
    factory
}

/// The field for characters instead of an icon.
fn text_field(before: &str, done: impl Fn(String) + 'static) -> gtk::Box {
    let text = if Kind::of(before) == Kind::Glyph {
        before
    } else {
        ""
    };
    let field = Field::new(&fl!("icon-characters"), text, characters, done);
    // The icons above are what the dialog is for.
    field.apply.remove_css_class("suggested-action");
    field.entry.set_hexpand(false);
    field.entry.set_width_chars(4);
    field.entry.set_max_width_chars(4);
    field.reason.set_hexpand(true);
    let row = gtk::Box::builder().css_classes(["characters"]).build();
    row.append(&gtk::Label::new(Some(&fl!("icon-or-characters"))));
    row.append(&field.row);
    row.append(&field.reason);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icons() -> Icons {
        let names = [
            "steam",
            "audio-volume-high-symbolic",
            "folder",
            "audio-card",
            "camera-photo-symbolic",
            "audio-card",
        ];
        Icons::new(names.map(String::from).to_vec(), &Apps::default())
    }

    fn search(is_symbolic: bool, query: &str) -> Vec<String> {
        let icons = icons();
        let found = icons.search(is_symbolic, query);
        found.iter().map(|entry| entry.icon.clone()).collect()
    }

    #[test]
    fn symbolic_icons_are_apart_from_the_others() {
        let all = ["audio-volume-high-symbolic", "camera-photo-symbolic"];
        assert_eq!(search(true, ""), all);
        assert_eq!(search(false, ""), ["audio-card", "folder", "steam"]);
    }

    #[test]
    fn the_icons_of_programs_come_first_under_their_names() {
        let apps = Apps::with_icons(&[
            ("Zweites Spiel", "steam_icon_1"),
            ("Klang", "audio-volume-high-symbolic"),
            ("Ordner", "folder"),
            ("Ohne", "not-in-the-theme"),
            ("Nochmal", "folder"),
            ("Weg", "/gibt/es/nicht.png"),
        ]);
        let names = [
            "audio-card",
            "audio-volume-high-symbolic",
            "folder",
            "steam_icon_1",
        ];
        let icons = Icons::new(names.map(String::from).to_vec(), &apps);
        let found = |is_symbolic, query: &str| -> Vec<_> {
            let found = icons.search(is_symbolic, query);
            found.iter().map(|entry| entry.icon.clone()).collect()
        };
        assert_eq!(found(false, ""), ["folder", "steam_icon_1", "audio-card"]);
        assert_eq!(found(false, "zweites"), ["steam_icon_1"]);
        assert_eq!(found(true, ""), ["audio-volume-high-symbolic"]);
    }

    #[test]
    fn an_icon_is_found_by_any_words_of_its_name() {
        assert_eq!(search(true, "Volume"), ["audio-volume-high-symbolic"]);
        assert_eq!(search(true, "high audio"), ["audio-volume-high-symbolic"]);
        assert_eq!(search(true, "camera-ph"), ["camera-photo-symbolic"]);
        assert!(search(true, "steam").is_empty());
    }

    #[test]
    fn one_or_two_characters_are_a_symbol() {
        assert_eq!(characters(" 1 "), Ok("1".into()));
        assert_eq!(characters("🎮"), Ok("🎮".into()));
        assert!(characters("abc").is_err());
        assert!(characters(" ").is_err());
    }
}
