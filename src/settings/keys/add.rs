//! The dialog that says what a key does: for a new one and to change one.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::Property;
use gtk::{gdk, glib};
use libadwaita as adw;

use super::apps::{App, Apps, Program};
use super::choices::{self, Kind, Offer};
use super::field::Field;
use super::rules::Choice;
use crate::config::Action;
use crate::fl;
use crate::ui::symbol::symbol;

fn icon_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Program => "view-app-grid-symbolic",
        Kind::Workspace => "view-paged-symbolic",
        Kind::Noctalia => "weather-clear-night-symbolic",
        Kind::Command => "utilities-terminal-symbolic",
        Kind::Deck => "video-display-symbolic",
    }
}

/// Gets the choice before the dialog closes.
type Done = Rc<dyn Fn(Choice)>;

/// Lets the user choose what a key does. `before` is what it does now.
pub fn choose(
    parent: &impl IsA<gtk::Widget>,
    apps: Rc<Apps>,
    theme: &gtk::IconTheme,
    before: Option<&Action>,
    done: impl Fn(Choice) + 'static,
) {
    let dialog = adw::Dialog::builder()
        .title(if before.is_some() {
            fl!("key-action-change")
        } else {
            fl!("key-add")
        })
        .content_width(720)
        .content_height(540)
        .build();
    let weak = dialog.downgrade();
    let done: Done = Rc::new(move |choice| {
        done(choice);
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });

    let first = before.map_or(Kind::Program, |action| {
        choices::describe(action, &apps).kind
    });
    let workspace = match before {
        Some(Action::Workspace { name }) => name.as_str(),
        _ => "",
    };
    let noctalia: Vec<_> = choices::noctalia(&apps).collect();
    let has_noctalia = !noctalia.is_empty();
    let deck: Vec<_> = choices::deck().collect();
    let programs = programs(&dialog, apps, before, theme, &done);
    let mut pages = vec![
        (Kind::Program, programs),
        (Kind::Workspace, workspaces(workspace, &done)),
        (Kind::Noctalia, offers(&noctalia, theme, &done)),
        (Kind::Command, command(before, &done)),
        (Kind::Deck, offers(&deck, theme, &done)),
    ];
    pages.retain(|(kind, _)| *kind != Kind::Noctalia || has_noctalia);

    let stack = gtk::Stack::builder().hexpand(true).build();
    let kinds = gtk::ListBox::builder()
        // Tab leads out of the list, not through all of it.
        .tab_behavior(gtk::ListTabBehavior::Item)
        .css_classes(["navigation-sidebar", "kinds"])
        .selection_mode(gtk::SelectionMode::Browse)
        .build();
    kinds.update_property(&[Property::Label(&fl!("action-kind"))]);
    for (kind, page) in &pages {
        let row = gtk::Box::builder().spacing(12).build();
        row.append(&gtk::Image::from_icon_name(icon_of(*kind)));
        row.append(&gtk::Label::new(Some(&kind.name())));
        kinds.append(&row);
        stack.add_child(&page.widget);
    }
    let widgets: Vec<_> = pages.iter().map(|(_, page)| page.widget.clone()).collect();
    let shown = stack.clone();
    kinds.connect_row_selected(move |_, row| {
        if let Some(widget) = row.and_then(|row| widgets.get(row.index() as usize)) {
            shown.set_visible_child(widget);
        }
    });
    // Enter leads to what belongs to the kind.
    let focuses: Vec<_> = pages.iter().map(|(_, page)| page.focus.clone()).collect();
    kinds.connect_row_activated(move |_, row| {
        if let Some(focus) = focuses.get(row.index() as usize) {
            focus.grab_focus();
        }
    });
    let position = pages.iter().position(|(kind, _)| *kind == first);
    let position = position.unwrap_or_default();
    kinds.select_row(kinds.row_at_index(position as i32).as_ref());

    let content = gtk::Box::builder().css_classes(["choose"]).build();
    content.append(&kinds);
    content.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    content.append(&stack);
    let view = adw::ToolbarView::builder().content(&content).build();
    view.add_top_bar(&adw::HeaderBar::new());
    dialog.set_child(Some(&view));
    dialog.set_focus(Some(&pages[position].1.focus));
    dialog.present(Some(parent));
}

struct PageOfKind {
    widget: gtk::Widget,
    /// What has the focus first.
    focus: gtk::Widget,
}

/// A search field and the installed programs. It begins at the one the key has.
fn programs(
    dialog: &adw::Dialog,
    apps: Rc<Apps>,
    before: Option<&Action>,
    theme: &gtk::IconTheme,
    done: &Done,
) -> PageOfKind {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(fl!("program-search"))
        .css_classes(["large"])
        .search_delay(0)
        .build();
    let list = gtk::ListBox::builder()
        .tab_behavior(gtk::ListTabBehavior::Item)
        .css_classes(["choices"])
        .selection_mode(gtk::SelectionMode::Browse)
        .build();
    list.update_property(&[Property::Label(&fl!("program-list"))]);
    let row = |app: &App| {
        let description = match (app.needs_terminal, app.description.as_str()) {
            (false, description) => description.to_owned(),
            (true, "") => fl!("program-terminal"),
            (true, description) => fl!("program-in-terminal", description = description),
        };
        let icon = choices::app(app).icon;
        (
            app.id.clone(),
            choice_row(&icon, theme, &app.name, &description),
        )
    };
    let rows: Vec<(String, gtk::ListBoxRow)> = apps.shown().map(row).collect();
    let nothing = adw::StatusPage::builder()
        .icon_name("edit-find-symbolic")
        .title(fl!("program-none"))
        .description(fl!("program-none-hint"))
        .css_classes(["compact"])
        .build();
    let scroller = scrolled(&list);
    let results = gtk::Stack::builder().vexpand(true).build();
    results.add_child(&scroller);
    results.add_child(&nothing);

    // What is in the list, in this order.
    let found: Rc<RefCell<Vec<String>>> = Rc::default();
    let show = {
        let (apps, found, list) = (apps.clone(), found.clone(), list.clone());
        let results = results.clone();
        move |query: &str| {
            let ids: Vec<_> = apps
                .search(query)
                .iter()
                .map(|app| app.id.clone())
                .collect();
            if *found.borrow() == ids {
                return;
            }
            // The same rows in another order: quick, and icons are not read again.
            list.remove_all();
            for id in &ids {
                if let Some((_, row)) = rows.iter().find(|(other, _)| other == id) {
                    list.append(row);
                }
            }
            if ids.is_empty() {
                results.set_visible_child(&nothing);
            } else {
                results.set_visible_child(&scroller);
            }
            found.replace(ids);
            // The one that Enter takes.
            list.select_row(list.row_at_index(0).as_ref());
            scroller.vadjustment().set_value(0.0);
        }
    };
    show("");
    if let Some(Program::App(app)) = before.and_then(|action| apps.program(action)) {
        let position = found.borrow().iter().position(|id| *id == app.id);
        let row = position.and_then(|position| list.row_at_index(position as i32));
        if let Some(row) = row {
            list.select_row(Some(&row));
            // Only then it has a place to scroll to.
            row.connect_map(show_row);
        }
    }
    let widget = column(&["programs"]);
    widget.append(&search);
    widget.append(&results);
    search.connect_search_changed(move |search| show(&search.text()));

    let take = {
        let done = done.clone();
        move |index: usize| {
            let app = found.borrow().get(index).cloned();
            let app = app.and_then(|id| apps.shown().find(|app| app.id == id).map(choices::app));
            if let Some(choice) = app {
                done(choice);
            }
        }
    };
    let take = Rc::new(take);
    let (clicked, entered) = (take.clone(), take);
    list.connect_row_activated(move |_, row| clicked(row.index() as usize));
    let selected = list.clone();
    search.connect_activate(move |_| {
        let row = selected.selected_row();
        entered(row.map_or(0, |row| row.index() as usize));
    });
    search.connect_stop_search({
        let dialog = dialog.downgrade();
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    connect_arrows(&search, &list);
    PageOfKind {
        focus: search.upcast(),
        widget: widget.upcast(),
    }
}

/// The arrow keys move the selection while the text stays where it is typed.
fn connect_arrows(search: &gtk::SearchEntry, list: &gtk::ListBox) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let moved = list.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let by = match key {
            gdk::Key::Down | gdk::Key::KP_Down => 1,
            gdk::Key::Up | gdk::Key::KP_Up => -1,
            _ => return glib::Propagation::Proceed,
        };
        let current = moved.selected_row().map_or(-1, |row| row.index());
        if let Some(row) = moved.row_at_index((current + by).max(0)) {
            moved.select_row(Some(&row));
            show_row(&row);
        }
        glib::Propagation::Stop
    });
    search.add_controller(keys);
    // Typing in the list goes on searching.
    search.set_key_capture_widget(Some(list));
}

fn show_row(row: &gtk::ListBoxRow) {
    let viewport = row.ancestor(gtk::Viewport::static_type());
    if let Some(viewport) = viewport.and_downcast::<gtk::Viewport>() {
        viewport.scroll_to(row, None);
    }
}

fn taker(done: &Done) -> impl Fn(Choice) + 'static {
    let done = done.clone();
    move |choice| done(choice)
}

fn workspaces(before: &str, done: &Done) -> PageOfKind {
    let numbers = gtk::Grid::builder()
        .css_classes(["numbers"])
        .column_homogeneous(true)
        .build();
    for number in 1..=9 {
        let text = number.to_string();
        let button = gtk::Button::with_label(&text);
        let name = fl!("workspace-number", number = &text);
        button.update_property(&[Property::Label(&name)]);
        if before == text {
            button.add_css_class("current");
        }
        let done = done.clone();
        button.connect_clicked(move |_| {
            if let Ok(choice) = choices::workspace(&text) {
                done(choice);
            }
        });
        numbers.attach(&button, (number - 1) % 3, (number - 1) / 3, 1, 1);
    }
    let first = numbers.child_at(0, 0).expect("nine buttons");
    let is_number = |text: &str| text.parse::<u8>().is_ok_and(|number| number < 10);
    let name = if is_number(before) { "" } else { before };
    let field = Field::new(
        &fl!("workspace-field"),
        name,
        choices::workspace,
        taker(done),
    );
    let widget = column(&["page"]);
    widget.append(&heading(&fl!("workspace-which")));
    widget.append(&numbers);
    widget.append(&heading(&fl!("workspace-other")));
    widget.append(&field.row);
    widget.append(&field.reason);
    PageOfKind {
        focus: if name.is_empty() {
            first
        } else {
            field.entry.upcast()
        },
        widget: scrolled(&widget).upcast(),
    }
}

fn command(before: Option<&Action>, done: &Done) -> PageOfKind {
    let line = choices::command_line(before);
    let before = before.cloned();
    let read = move |line: &str| choices::command(line, before.as_ref());
    let field = Field::new(&fl!("action-command"), &line, read, taker(done));
    field.entry.add_css_class("monospace");
    let example = format!("notify-send '{}'", fl!("command-example"));
    field.entry.set_placeholder_text(Some(&example));
    let widget = column(&["page"]);
    widget.append(&heading(&fl!("command-which")));
    widget.append(&field.row);
    widget.append(&field.reason);
    for text in [fl!("command-hint"), fl!("command-secrets")] {
        let hint = text_label(&text);
        hint.add_css_class("dim-label");
        widget.append(&hint);
    }
    PageOfKind {
        focus: field.entry.upcast(),
        widget: scrolled(&widget).upcast(),
    }
}

fn offers(offers: &[&'static Offer], theme: &gtk::IconTheme, done: &Done) -> PageOfKind {
    let list = gtk::ListBox::builder()
        .tab_behavior(gtk::ListTabBehavior::Item)
        .css_classes(["choices"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    for offer in offers {
        list.append(&choice_row(
            offer.icon,
            theme,
            &(offer.name)(),
            &(offer.description)(),
        ));
    }
    let (chosen, done) = (offers.to_vec(), done.clone());
    list.connect_row_activated(move |_, row| {
        if let Some(offer) = chosen.get(row.index() as usize) {
            done(offer.choice());
        }
    });
    let widget = column(&["offers"]);
    widget.append(&list);
    let first = list.row_at_index(0).map(Cast::upcast);
    PageOfKind {
        focus: first.unwrap_or_else(|| list.clone().upcast()),
        widget: scrolled(&widget).upcast(),
    }
}

/// Icon, name and a few words about it.
fn choice_row(
    icon: &str,
    theme: &gtk::IconTheme,
    name: &str,
    description: &str,
) -> gtk::ListBoxRow {
    let line = |text: &str, class: &str| {
        gtk::Label::builder()
            .label(text)
            .css_classes([class])
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build()
    };
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    texts.append(&line(name, "name"));
    if !description.is_empty() {
        texts.append(&line(description, "description"));
    }
    let content = gtk::Box::builder().css_classes(["choice"]).build();
    content.append(&symbol(icon, theme));
    content.append(&texts);
    let row = gtk::ListBoxRow::builder().child(&content).build();
    row.update_property(&[Property::Label(name), Property::Description(description)]);
    row
}

fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build()
}

fn column(classes: &[&str]) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(classes.to_vec())
        .build()
}

fn heading(text: &str) -> gtk::Label {
    let heading = text_label(text);
    heading.add_css_class("heading");
    heading
}

fn text_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build()
}
