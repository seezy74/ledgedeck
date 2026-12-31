//! The frame of the settings window: the list of areas, undo and redo, and the
//! notice above the areas if something is wrong with the file.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use libadwaita as adw;

use super::area::{Access, Area, undoes_itself};
use super::session::{Session, Update};
use super::store::{Problem, Version};
use super::title::Title;
use super::{connections, home, keys};
use crate::fl;

/// The action that opens another area, with its ID.
pub const SHOW_AREA: &str = "win.show-area";
pub const CONNECTIONS: &str = "connections";

struct Section {
    id: &'static str,
    title: fn() -> String,
    icon: &'static str,
    build: fn(Access) -> Rc<dyn Area>,
    /// Useless as long as the file is broken.
    needs_file: bool,
}

const SECTIONS: [Section; 3] = [
    Section {
        id: "keys",
        title: || fl!("section-keys"),
        icon: "view-app-grid-symbolic",
        build: keys::build,
        needs_file: true,
    },
    Section {
        id: "home-assistant",
        title: || "Home Assistant".to_owned(),
        icon: "go-home-symbolic",
        build: home::build,
        needs_file: true,
    },
    Section {
        id: CONNECTIONS,
        title: || fl!("section-connections"),
        icon: "network-transmit-receive-symbolic",
        build: connections::build,
        needs_file: false,
    },
];

const WIDTH: i32 = 1180;
const HEIGHT: i32 = 760;
const MIN_WIDTH: i32 = 960;
const MIN_HEIGHT: i32 = 640;
const SIDEBAR: f64 = 200.0;

pub struct Window {
    window: adw::ApplicationWindow,
    session: Rc<Session>,
    access: Access,
    areas: Vec<Rc<dyn Area>>,
    /// Whether the areas have shown any configuration yet.
    is_filled: Cell<bool>,
    notice: Notice,
    undo: Step,
    redo: Step,
    is_closing: Cell<bool>,
    /// The last message that has come during a dialog.
    unsaid: RefCell<Option<String>>,
}

impl Window {
    pub fn new(app: &adw::Application, session: Rc<Session>) -> Rc<Self> {
        let toasts = adw::ToastOverlay::new();
        let access = Access::new(session.clone(), toasts.clone());

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .vexpand(true)
            .build();
        let mut areas = Vec::new();
        let list = adw::SidebarSection::new();
        for section in &SECTIONS {
            let item = adw::SidebarItem::new(&(section.title)());
            item.set_icon_name(Some(section.icon));
            list.append(item);
            let area = (section.build)(access.clone());
            stack.add_named(&area.widget(), Some(section.id));
            areas.push(area);
        }

        let undo = Step::new("undo", "edit-undo-symbolic", |step| match step {
            Some(step) => fl!("undo-step", step = step),
            None => fl!("undo"),
        });
        let redo = Step::new("redo", "edit-redo-symbolic", |step| match step {
            Some(step) => fl!("redo-step", step = step),
            None => fl!("redo"),
        });
        let header = adw::HeaderBar::new();
        header.pack_start(&undo.button);
        header.pack_start(&redo.button);

        let notice = Notice::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&notice.card);
        body.append(&stack);
        toasts.set_child(Some(&body));
        let content = adw::ToolbarView::builder().content(&toasts).build();
        content.add_top_bar(&header);
        let content = adw::NavigationPage::new(&content, &(SECTIONS[0].title)());

        let sidebar = adw::Sidebar::new();
        sidebar.append(list);
        let page = content.clone();
        let areas_of_list = stack.clone();
        sidebar.connect_selected_notify(move |sidebar| {
            if let Some(section) = SECTIONS.get(sidebar.selected() as usize) {
                areas_of_list.set_visible_child_name(section.id);
                page.set_title(&(section.title)());
            }
        });
        let show_area = gio::SimpleAction::new("show-area", Some(glib::VariantTy::STRING));
        let areas_in_sidebar = sidebar.clone();
        show_area.connect_activate(move |_, id| {
            let id = id.and_then(glib::Variant::str);
            let area = SECTIONS.iter().position(|area| Some(area.id) == id);
            if let Some(area) = area {
                areas_in_sidebar.set_selected(area as u32);
                // What had the focus is no longer visible.
                areas_in_sidebar.grab_focus();
            }
        });
        let sidebar = adw::ToolbarView::builder().content(&sidebar).build();
        sidebar.add_top_bar(&adw::HeaderBar::new());
        let split = adw::NavigationSplitView::builder()
            .sidebar(&adw::NavigationPage::new(&sidebar, "LedgeDeck"))
            .content(&content)
            .min_sidebar_width(SIDEBAR)
            .max_sidebar_width(SIDEBAR)
            .build();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(fl!("window-title"))
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .width_request(MIN_WIDTH)
            .height_request(MIN_HEIGHT)
            .content(&split)
            .build();
        window.add_action(&show_area);

        let this = Rc::new(Self {
            window,
            session,
            access,
            areas,
            is_filled: Cell::new(false),
            notice,
            undo,
            redo,
            is_closing: Cell::new(false),
            unsaid: RefCell::default(),
        });
        this.connect();
        this.fill(&Update::Replaced);
        this.show_status();
        this
    }

    pub fn present(&self) {
        self.window.present();
    }

    fn connect(self: &Rc<Self>) {
        // The window lives as long as the program, so nobody has to let go of it.
        let this = self.clone();
        self.session.listen(move |update| this.update(update));

        let this = self.clone();
        self.undo.connect(&self.window, move || {
            if !this.access.drop_invalid_input() {
                this.session.undo();
            }
        });
        let session = self.session.clone();
        self.redo.connect(&self.window, move || session.redo());
        self.window.add_controller(self.shortcuts());

        let session = self.session.clone();
        self.notice.retry.connect_clicked(move |_| session.retry());
        let session = self.session.clone();
        self.notice
            .restore
            .connect_clicked(move |_| session.restore_backup());
        let session = self.session.clone();
        self.notice
            .create
            .connect_clicked(move |_| session.create_file());
        let this = self.clone();
        self.notice.open.connect_clicked(move |_| this.open_file());
        let versions = [
            (&self.notice.file, Version::File),
            (&self.notice.mine, Version::Mine),
        ];
        for (button, version) in versions {
            let this = self.clone();
            button.connect_clicked(move |_| {
                if let Err(reason) = this.session.resolve(version) {
                    this.notice.show_reason(&reason);
                }
            });
        }

        let this = self.clone();
        self.window.connect_visible_dialog_notify(move |window| {
            if window.visible_dialog().is_none()
                && let Some(text) = this.unsaid.take()
            {
                this.access.toast(&text);
            }
        });

        let this = self.clone();
        self.window.connect_close_request(move |_| this.close());
    }

    /// Not as accelerators of the application: those would also take the keys away
    /// from a search field.
    fn shortcuts(&self) -> gtk::ShortcutController {
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_propagation_phase(gtk::PropagationPhase::Capture);
        let shift = gdk::ModifierType::SHIFT_MASK;
        for (modifiers, action) in [
            (gdk::ModifierType::empty(), "win.undo"),
            (shift, "win.redo"),
        ] {
            let trigger =
                gtk::KeyvalTrigger::new(gdk::Key::z, gdk::ModifierType::CONTROL_MASK | modifiers);
            let run = gtk::CallbackAction::new(move |widget, _| {
                let focus = widget.root().and_then(|root| root.focus());
                if undoes_itself(focus) {
                    return glib::Propagation::Proceed;
                }
                let window = widget.downcast_ref::<adw::ApplicationWindow>();
                if window.is_some_and(|window| window.visible_dialog().is_some()) {
                    // Nothing changes behind a dialog, where nobody sees it.
                    return glib::Propagation::Stop;
                }
                // Does nothing if there is nothing to undo.
                let _ = widget.activate_action(action, None);
                glib::Propagation::Stop
            });
            shortcuts.add_shortcut(gtk::Shortcut::new(Some(trigger), Some(run)));
        }
        shortcuts
    }

    fn update(&self, update: Update) {
        let had_invalid_input = self.access.has_invalid_input();
        if !matches!(update, Update::Status | Update::BackupFailed(_)) {
            self.fill(&update);
        }
        let is_input_lost = had_invalid_input && !self.access.has_invalid_input();
        let is_expected = update == Update::NewLogin && self.access.is_from_login();
        // The buttons still show how it was before.
        let had_steps = [&self.undo, &self.redo].map(|step| step.action.is_enabled());
        let loss = Loss {
            input: is_input_lost,
            steps: had_steps.contains(&true),
        };
        if let Some(gone) = self.access.take_gone() {
            // Says also that the file has changed.
            self.say(&gone);
        } else if is_expected && !is_input_lost {
            // The dialog of the login has said so already.
        } else if let Some(message) = message(&update, loss) {
            self.say(&message);
        }
        self.show_status();
    }

    /// Below a dialog nobody would see it, so it waits until that is closed.
    fn say(&self, text: &str) {
        if self.window.visible_dialog().is_some() {
            self.unsaid.replace(Some(text.to_owned()));
        } else {
            self.access.toast(text);
        }
    }

    fn fill(&self, update: &Update) {
        // Until the file is valid for the first time there is nothing to show.
        if self.is_filled.get() || self.session.store().is_editable() {
            self.is_filled.set(true);
            self.access.refresh(update, &self.areas);
        }
    }

    fn show_status(&self) {
        self.access.check_offer();
        let store = self.session.store();
        for (section, area) in SECTIONS.iter().zip(&self.areas) {
            let is_usable = store.is_editable() || !section.needs_file;
            let area = area.widget();
            let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
            if !is_usable && focus.is_some_and(|focus| focus.is_ancestor(&area)) {
                // What is being typed must not press one of the buttons above.
                gtk::prelude::GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
            }
            area.set_sensitive(is_usable);
        }
        let undo = if self.access.has_invalid_input() {
            Some(&Title::Typing)
        } else {
            store.undo_title()
        };
        self.undo.show(undo);
        self.redo.show(store.redo_title());
        self.notice.show(store.problem().as_ref(), &self.session);
    }

    fn open_file(self: &Rc<Self>) {
        let file = gio::File::for_path(self.session.path());
        let this = self.clone();
        gtk::FileLauncher::new(Some(&file)).launch(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |result| {
                if let Err(error) = result
                    && !is_cancelled(&error)
                {
                    let error = error.to_string();
                    tracing::warn!("{}", fl!("file-not-opened", error = error));
                    this.access.toast(&fl!("file-no-program"));
                }
            },
        );
    }

    /// Writes first what is not written yet.
    fn close(self: &Rc<Self>) -> glib::Propagation {
        if self.session.store().is_saved() && !self.access.has_invalid_input() {
            return glib::Propagation::Proceed;
        }
        if !self.is_closing.replace(true) {
            let this = self.clone();
            glib::spawn_future_local(async move {
                let failure = this.session.finish().await.err();
                let is_invalid = this.access.has_invalid_input();
                let leave = match what_is_lost(failure.as_deref(), is_invalid) {
                    Some((heading, reason)) => this.leave_anyway(&heading, &reason).await,
                    None => true,
                };
                this.is_closing.set(false);
                if leave {
                    this.window.destroy();
                }
            });
        }
        glib::Propagation::Stop
    }

    async fn leave_anyway(&self, heading: &str, reason: &str) -> bool {
        let dialog = adw::AlertDialog::new(Some(heading), Some(reason));
        dialog.add_responses(&[
            ("stay", &fl!("close-stay")),
            ("leave", &fl!("close-anyway")),
        ]);
        dialog.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("stay"));
        dialog.set_close_response("stay");
        dialog.choose_future(Some(&self.window)).await == "leave"
    }
}

/// What may be gone after everything shows another configuration.
#[derive(Debug, Clone, Copy, Default)]
struct Loss {
    /// Invalid text in a field.
    input: bool,
    /// There was something to undo or to redo.
    steps: bool,
}

/// What the user has to be told. Must fit into the smallest window.
fn message(update: &Update, loss: Loss) -> Option<String> {
    Some(match (update, loss.input) {
        (Update::Reloaded, false) if loss.steps => fl!("file-reloaded-steps"),
        (Update::Reloaded | Update::NewLogin, false) => fl!("file-reloaded"),
        (Update::Reloaded | Update::NewLogin, true) => fl!("file-reloaded-input"),
        (Update::BackupRestored, false) => fl!("file-restored"),
        (Update::BackupRestored, true) => fl!("file-restored-input"),
        (Update::Replaced, true) => fl!("input-discarded"),
        (Update::BackupFailed(reason), _) => reason.clone(),
        (Update::Replaced, false) | (Update::Edited | Update::Status, _) => return None,
    })
}

/// The question before closing, if closing now loses something.
fn what_is_lost(failure: Option<&str>, is_invalid: bool) -> Option<(String, String)> {
    match (failure, is_invalid) {
        (Some(reason), false) => Some((fl!("close-not-saved"), reason.to_owned())),
        (Some(reason), true) => {
            let reason = fl!("close-both", reason = reason);
            Some((fl!("close-not-saved"), reason))
        }
        (None, true) => Some((fl!("close-invalid"), fl!("close-invalid-where"))),
        (None, false) => None,
    }
}

/// Whether the user has closed the choice of a program.
fn is_cancelled(error: &glib::Error) -> bool {
    error.matches(gtk::DialogError::Dismissed)
        || error.matches(gtk::DialogError::Cancelled)
        || error.matches(gio::IOErrorEnum::Cancelled)
}

/// Undo or redo: a button and an action of the window.
struct Step {
    /// What the button says about the step it is for, if there is one.
    tooltip: fn(Option<String>) -> String,
    button: gtk::Button,
    action: gio::SimpleAction,
}

impl Step {
    fn new(action: &str, icon: &str, tooltip: fn(Option<String>) -> String) -> Self {
        let button = gtk::Button::from_icon_name(icon);
        button.set_action_name(Some(&format!("win.{action}")));
        Self {
            tooltip,
            button,
            action: gio::SimpleAction::new(action, None),
        }
    }

    fn connect(&self, window: &adw::ApplicationWindow, run: impl Fn() + 'static) {
        self.action.connect_activate(move |_, _| run());
        window.add_action(&self.action);
    }

    /// With the title of what it would do, `None` if there is nothing.
    fn show(&self, title: Option<&Title>) {
        self.action.set_enabled(title.is_some());
        let tooltip = (self.tooltip)(title.map(Title::text));
        self.button.set_tooltip_text(Some(&tooltip));
    }
}

/// Says what is wrong with the file and what can be done about it.
struct Notice {
    card: gtk::Box,
    icon: gtk::Image,
    heading: gtk::Label,
    text: gtk::Label,
    /// Why the last attempt to solve it has failed.
    reason: gtk::Label,
    open: gtk::Button,
    restore: gtk::Button,
    retry: gtk::Button,
    create: gtk::Button,
    file: gtk::Button,
    mine: gtk::Button,
}

impl Notice {
    fn new() -> Self {
        let label = |class: &str| {
            gtk::Label::builder()
                .css_classes([class])
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build()
        };
        let (heading, text, reason) = (label("heading"), label("text"), label("reason"));
        // To look for the line, or to ask somebody.
        text.set_selectable(true);
        text.set_focusable(false);
        let texts = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["texts"])
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        for label in [&heading, &text, &reason] {
            texts.append(label);
        }

        let button = |label: String| {
            gtk::Button::builder()
                .label(label)
                .valign(gtk::Align::Center)
                .build()
        };
        let open = button(fl!("file-open"));
        let restore = button(fl!("file-restore"));
        let retry = button(fl!("try-again"));
        let create = button(fl!("file-create"));
        let file = button(fl!("file-keep-theirs"));
        let mine = button(fl!("file-keep-mine"));
        let icon = gtk::Image::builder().valign(gtk::Align::Start).build();
        let card = gtk::Box::builder()
            .css_classes(["card", "notice"])
            .accessible_role(gtk::AccessibleRole::Alert)
            .visible(false)
            .build();
        card.append(&icon);
        card.append(&texts);
        for button in [&open, &restore, &retry, &create, &file, &mine] {
            card.append(button);
        }
        Self {
            card,
            icon,
            heading,
            text,
            reason,
            open,
            restore,
            retry,
            create,
            file,
            mine,
        }
    }

    fn show(&self, problem: Option<&Problem>, session: &Session) {
        self.card.set_visible(problem.is_some());
        let Some(problem) = problem else {
            return;
        };
        let (heading, text) = match problem {
            Problem::Broken(error) => (fl!("file-broken-title"), error.to_string()),
            Problem::Conflict => (fl!("file-conflict-title"), fl!("file-conflict")),
            Problem::Gone => (fl!("file-gone-title"), fl!("file-gone-advice")),
            Problem::NotWritten(reason) => (fl!("file-not-saved"), (*reason).to_owned()),
        };
        self.icon.set_icon_name(Some(match problem {
            Problem::Conflict => "dialog-question-symbolic",
            _ => "dialog-warning-symbolic",
        }));
        self.heading.set_label(&heading);
        self.text.set_label(&text);
        self.reason.set_visible(false);
        let is_broken = matches!(problem, Problem::Broken(_));
        let is_conflict = *problem == Problem::Conflict;
        self.open.set_visible(is_broken);
        self.restore.set_visible(is_broken && session.has_backup());
        self.retry
            .set_visible(matches!(problem, Problem::NotWritten(_)));
        self.create.set_visible(*problem == Problem::Gone);
        self.file.set_visible(is_conflict);
        self.mine.set_visible(is_conflict);
        if is_conflict {
            self.card.remove_css_class("error");
        } else {
            self.card.add_css_class("error");
        }
    }

    fn show_reason(&self, reason: &str) {
        self.reason
            .set_label(&fl!("file-mine-invalid", reason = reason));
        self.reason.set_visible(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    #[test]
    fn lost_input_is_mentioned() {
        for (language, invalid) in [
            (Language::En, "nvalid text"),
            (Language::De, "ungültige Eingabe"),
        ] {
            let _language = speak(language);
            lost_input_is_called(invalid);
        }
    }

    fn lost_input_is_called(invalid: &str) {
        let nothing = Loss::default();
        let input = Loss {
            input: true,
            steps: false,
        };
        let reloaded = message(&Update::Reloaded, nothing).unwrap();
        assert!(!reloaded.contains(invalid), "{reloaded}");
        for update in [
            Update::Reloaded,
            Update::NewLogin,
            Update::BackupRestored,
            Update::Replaced,
        ] {
            let message = message(&update, input).unwrap();
            assert!(message.contains(invalid), "{message}");
        }
        assert_eq!(message(&Update::Replaced, nothing), None);
        // The field itself may have been deleted.
        assert_eq!(message(&Update::Edited, input), None);
        let failed = Update::BackupFailed("voll".into());
        assert_eq!(message(&failed, nothing).as_deref(), Some("voll"));
    }

    #[test]
    fn lost_steps_are_mentioned() {
        let steps = Loss {
            input: false,
            steps: true,
        };
        for (language, undo) in [(Language::En, "be undone"), (Language::De, "Rückgängig")] {
            let _language = speak(language);
            let says_so = |update, loss| message(&update, loss).unwrap().contains(undo);
            assert!(says_so(Update::Reloaded, steps));
            assert!(!says_so(Update::Reloaded, Loss::default()));
            // They are still there.
            assert!(!says_so(Update::NewLogin, steps));
        }
    }

    #[test]
    fn closing_asks_once_about_everything_that_is_lost() {
        let _german = speak(Language::De);
        assert_eq!(what_is_lost(None, false), None);
        let (heading, _) = what_is_lost(None, true).unwrap();
        assert!(heading.contains("ungültig"), "{heading}");
        let (heading, reason) = what_is_lost(Some("Voll."), false).unwrap();
        assert!(heading.contains("nicht gespeichert"), "{heading}");
        assert_eq!(reason, "Voll.");
        let (_, reason) = what_is_lost(Some("Voll."), true).unwrap();
        assert_eq!(
            reason,
            "Voll.\n\nEine Eingabe ist ungültig und wird nicht gespeichert."
        );
    }

    #[test]
    fn closing_the_choice_of_a_program_is_no_error() {
        let cancelled = [
            glib::Error::new(gtk::DialogError::Dismissed, ""),
            glib::Error::new(gtk::DialogError::Cancelled, ""),
            glib::Error::new(gio::IOErrorEnum::Cancelled, ""),
        ];
        assert!(cancelled.iter().all(is_cancelled));
        for error in [
            glib::Error::new(gtk::DialogError::Failed, ""),
            glib::Error::new(gio::IOErrorEnum::NotFound, ""),
        ] {
            assert!(!is_cancelled(&error));
        }
    }
}
