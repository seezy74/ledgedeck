//! The dialog that leads through a login: what to do elsewhere, the questions,
//! waiting, and the result. It only shows what the [`Attempt`] asks for.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::{Property, Relation};
use gtk::glib;
use libadwaita as adw;
use tokio::sync::oneshot;

use super::attempt::{Attempt, Step};
use super::cards::Service;
use super::form::{Field, Form};
use super::prose::{Block, blocks, headline};
use crate::dialogue::{Guide, Question};
use crate::fl;
use crate::hass::setup::token_name;
use crate::secrets::Secret;
use crate::ui::set_class;

const WIDTH: i32 = 600;
const HEIGHT: i32 = 590;
/// How long a button says that something has been copied.
const COPIED: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Guide,
    Form,
    Waiting,
    Success,
    Failure,
}

impl Page {
    /// Where it is in the stack. Both results look alike.
    fn name(self) -> &'static str {
        match self {
            Self::Guide => "guide",
            Self::Form => "form",
            Self::Waiting => "waiting",
            Self::Success | Self::Failure => "result",
        }
    }
}

/// How it has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Stored,
    /// The user has closed the dialog, and nothing has changed.
    Cancelled,
    /// The dialog was closed before it could say what has gone wrong.
    Failed(String),
}

type Start = Box<dyn Fn() -> io::Result<(Attempt, async_channel::Receiver<Step>)>>;

pub struct Login {
    service: Service,
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    back: gtk::Button,
    next: gtk::Button,
    guide: gtk::Box,
    text: Entry,
    secret: Entry,
    waiting: Message,
    result: Message,
    result_mark: gtk::Image,
    page: Cell<Page>,
    /// Answers the guide.
    seen: RefCell<Option<oneshot::Sender<()>>>,
    /// The user has gone on from the guide once. After that it does not come
    /// again by itself.
    is_guide_seen: Cell<bool>,
    form: RefCell<Form>,
    attempt: RefCell<Option<Attempt>>,
    /// Counts the attempts, so that nobody listens to an old one.
    number: Cell<u64>,
    start: Start,
    ended: Box<dyn Fn(End)>,
    is_closed: Cell<bool>,
    this: Weak<Self>,
}

/// A question with its field.
struct Entry {
    root: gtk::Box,
    name: gtk::Label,
    entry: gtk::Editable,
    hint: gtk::Label,
    problem: gtk::Label,
}

/// A title and what else there is to say.
struct Message {
    root: gtk::Box,
    title: gtk::Label,
    body: gtk::Box,
}

impl Login {
    /// Opens the dialog and begins. `start` begins an attempt, `ended` is called
    /// once: as soon as a login is stored, or when the dialog closes without.
    pub fn open(
        parent: &impl IsA<gtk::Widget>,
        service: Service,
        start: impl Fn() -> io::Result<(Attempt, async_channel::Receiver<Step>)> + 'static,
        ended: impl Fn(End) + 'static,
    ) -> Rc<Self> {
        let guide = column("guide");
        let text = Entry::new(&gtk::Entry::new());
        let secret = Entry::new(&gtk::PasswordEntry::builder().show_peek_icon(false).build());
        secret.name.set_label(&fl!("hass-token-name"));
        secret.hint.set_label(&fl!("login-token-hint"));
        secret.root.set_visible(service == Service::HomeAssistant);
        let form = column("form");
        form.set_valign(gtk::Align::Center);
        form.append(&text.root);
        form.append(&secret.root);

        let waiting = Message::new();
        waiting.root.prepend(
            &adw::Spinner::builder()
                .width_request(48)
                .height_request(48)
                .build(),
        );
        waiting.show(&fl!("login-moment"), &[]);
        let result = Message::new();
        let result_mark = gtk::Image::builder().css_classes(["mark"]).build();
        result.root.prepend(&result_mark);

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(120)
            .vexpand(true)
            .build();
        for (page, widget) in [
            (Page::Guide, &guide),
            (Page::Form, &form),
            (Page::Waiting, &waiting.root),
            (Page::Success, &result.root),
        ] {
            let scroller = gtk::ScrolledWindow::builder()
                .child(widget)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build();
            stack.add_named(&scroller, Some(page.name()));
        }
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));

        let back = gtk::Button::builder().label(fl!("button-back")).build();
        let next = gtk::Button::builder()
            .label(fl!("button-continue"))
            .css_classes(["suggested-action"])
            .hexpand(true)
            .halign(gtk::Align::End)
            .build();
        let buttons = gtk::Box::builder().css_classes(["steps"]).build();
        buttons.append(&back);
        buttons.append(&next);
        let view = adw::ToolbarView::builder().content(&toasts).build();
        view.add_top_bar(&adw::HeaderBar::new());
        view.add_bottom_bar(&buttons);
        let dialog = adw::Dialog::builder()
            .title(service.name())
            .css_classes(["login"])
            .content_width(WIDTH)
            .content_height(HEIGHT)
            .child(&view)
            .build();

        let login = Rc::new_cyclic(|this| Self {
            service,
            dialog,
            toasts,
            stack,
            back,
            next,
            guide,
            text,
            secret,
            waiting,
            result,
            result_mark,
            page: Cell::new(Page::Waiting),
            seen: RefCell::default(),
            is_guide_seen: Cell::default(),
            form: RefCell::default(),
            attempt: RefCell::default(),
            number: Cell::default(),
            start: Box::new(start),
            ended: Box::new(ended),
            is_closed: Cell::default(),
            this: this.clone(),
        });
        login.connect();
        login.show(Page::Waiting);
        login.begin(Form::default());
        login.dialog.present(Some(parent));
        login
    }

    fn connect(&self) {
        let this = self.this.clone();
        self.next.connect_clicked(move |_| {
            if let Some(login) = this.upgrade() {
                login.go_on();
            }
        });
        let this = self.this.clone();
        self.back.connect_clicked(move |_| {
            if let Some(login) = this.upgrade() {
                login.go_back();
            }
        });
        for field in [&self.text, &self.secret] {
            let this = self.this.clone();
            field.entry.connect_changed(move |entry| {
                if let Some(login) = this.upgrade() {
                    // Emptying it is not an answer yet.
                    if !entry.text().is_empty() {
                        for field in [&login.text, &login.secret] {
                            if field.entry == *entry {
                                field.mark(None);
                            }
                        }
                    }
                    login.name_secret();
                    login.show_buttons();
                }
            });
            let this = self.this.clone();
            // Both kinds of fields have this signal, but no common type for it.
            field.entry.connect_local("activate", false, move |_| {
                if let Some(login) = this.upgrade()
                    && login.next.is_sensitive()
                {
                    login.go_on();
                }
                None
            });
        }
        let this = self.this.clone();
        self.dialog.connect_closed(move |_| {
            if let Some(login) = this.upgrade() {
                login.close();
            }
        });
    }

    /// The window is closing. What is being stored is completed first.
    pub fn end(&self) {
        if let Some(attempt) = self.attempt.take() {
            attempt.end();
        }
    }

    /// Ends the attempt unless it is being stored, which nobody has to see.
    fn close(&self) {
        self.is_closed.set(true);
        self.clear_secret();
        if self.cancel() && self.page.get() != Page::Success {
            (self.ended)(End::Cancelled);
        }
    }

    /// `false` if it is too late for that.
    fn cancel(&self) -> bool {
        let mut attempt = self.attempt.borrow_mut();
        let is_cancelled = attempt.as_mut().is_none_or(Attempt::cancel);
        if is_cancelled {
            *attempt = None;
        }
        is_cancelled
    }

    fn begin(&self, form: Form) {
        self.form.replace(form);
        let number = self.number.get() + 1;
        self.number.set(number);
        let steps = match (self.start)() {
            Ok((attempt, steps)) => {
                self.attempt.replace(Some(attempt));
                steps
            }
            Err(error) => {
                let error = error.to_string();
                self.fail(&fl!("login-not-starting", error = error));
                return;
            }
        };
        let this = self.this.clone();
        glib::spawn_future_local(async move {
            // Until the login is stored even if the dialog is closed.
            while let Ok(step) = steps.recv().await {
                let Some(login) = this.upgrade().filter(|it| it.number.get() == number) else {
                    return;
                };
                login.take(step);
            }
        });
    }

    fn take(&self, step: Step) {
        match step {
            Step::Explain(guide, seen) => {
                self.fill_guide(&guide);
                if self.is_guide_seen.get() {
                    let _ = seen.send(());
                } else {
                    self.seen.replace(Some(seen));
                    self.show(Page::Guide);
                }
            }
            Step::Ask(question, reply) => {
                self.fill_question(&question);
                let text = self.text.entry.text();
                let is_open = self.form.borrow_mut().ask(reply, &text);
                self.show_form(is_open);
            }
            Step::AskSecret(reply) => {
                let text = self.text.entry.text();
                let read = || self.secret();
                let is_open = self.form.borrow_mut().ask_secret(reply, &text, read);
                self.show_form(is_open);
            }
            Step::Refuse(reason) => {
                let refused = self.form.borrow_mut().refuse();
                let entry = match refused {
                    Field::Text => &self.text,
                    Field::Secret => {
                        self.clear_secret();
                        &self.secret
                    }
                };
                entry.mark(Some(&reason));
                self.show(Page::Form);
                entry.entry.grab_focus();
            }
            Step::RejectSecret => self.clear_secret(),
            Step::Wait(message) => {
                let (title, rest) = headline(&message);
                self.waiting.show(&title, &[Block::Paragraph(rest)]);
                self.show(Page::Waiting);
                self.announce(&message);
            }
            Step::Store => self.back.set_visible(false),
            Step::Done(result) => {
                self.attempt.take();
                match result {
                    Ok(message) => {
                        self.clear_secret();
                        (self.ended)(End::Stored);
                        // What the login has found out, what comes next, and what the
                        // deck does now.
                        let mut lines = message.trim().lines();
                        let (title, rest) = headline(lines.next().unwrap_or_default());
                        let mut said = vec![Block::Paragraph(rest)];
                        said.extend(lines.map(|line| Block::Paragraph(line.to_owned())));
                        self.result.show(&title, &said);
                        self.show(Page::Success);
                        self.announce(&message);
                    }
                    Err(reason) if self.is_closed.get() => (self.ended)(End::Failed(reason)),
                    Err(reason) => self.fail(&reason),
                }
            }
        }
    }

    fn fail(&self, reason: &str) {
        self.result.show(&fl!("login-failed"), &blocks(reason));
        self.show(Page::Failure);
        self.announce(reason);
    }

    /// It stays in its field for another attempt, such as with the right address.
    fn secret(&self) -> Secret {
        Secret::new(self.secret.entry.text())
    }

    /// Empties the field for good: nothing can be undone there.
    fn clear_secret(&self) {
        self.secret.entry.set_text("");
    }

    fn go_on(&self) {
        match self.page.get() {
            Page::Guide => {
                self.is_guide_seen.set(true);
                match self.seen.take() {
                    Some(seen) => {
                        let _ = seen.send(());
                    }
                    // Back from the questions, which are still open.
                    None => self.show(Page::Form),
                }
            }
            Page::Form => {
                self.text.mark(None);
                self.secret.mark(None);
                let text = self.text.entry.text();
                let mut form = self.form.borrow_mut();
                form.confirm(&text, || self.secret());
            }
            Page::Failure => {
                // What was entered may be right by now. With Home Assistant the
                // address may also be wrong, so the questions come first.
                let mut form = Form::default();
                if self.service == Service::Discord && !self.text.entry.text().is_empty() {
                    form.confirm("", || unreachable!("nobody has asked"));
                }
                self.show(Page::Waiting);
                self.begin(form);
            }
            Page::Waiting => {}
            Page::Success => {
                self.dialog.close();
            }
        }
    }

    fn go_back(&self) {
        match self.page.get() {
            Page::Form => self.show(Page::Guide),
            // Begins anew at the questions, with what has been entered.
            Page::Waiting | Page::Failure if self.cancel() => self.begin(Form::default()),
            _ => {}
        }
    }

    /// Unless the answers were there already.
    fn show_form(&self, is_open: bool) {
        if is_open && self.page.get() != Page::Form {
            self.show(Page::Form);
        }
    }

    fn show(&self, page: Page) {
        self.page.set(page);
        self.stack.set_visible_child_name(page.name());
        self.back.set_visible(match page {
            Page::Guide | Page::Success => false,
            Page::Form => true,
            Page::Waiting => self.is_guide_seen.get(),
            // For the other one there is nothing to go back to but the same.
            Page::Failure => self.service == Service::Discord && !self.text.entry.text().is_empty(),
        });
        self.next.set_visible(page != Page::Waiting);
        self.next.set_label(&match page {
            Page::Guide | Page::Form | Page::Waiting => fl!("button-continue"),
            Page::Success => fl!("button-close"),
            Page::Failure => fl!("try-again"),
        });
        self.show_buttons();
        set_class(&self.result.root, "failure", page == Page::Failure);
        self.result_mark.set_icon_name(Some(match page {
            Page::Failure => "dialog-warning-symbolic",
            _ => "object-select-symbolic",
        }));
        match page {
            Page::Form => {
                let is_empty = |entry: &Entry| entry.entry.text().is_empty();
                let is_next = self.secret.root.get_visible()
                    && is_empty(&self.secret)
                    && !is_empty(&self.text);
                if is_next {
                    self.secret.entry.grab_focus()
                } else {
                    self.text.entry.grab_focus()
                }
            }
            Page::Waiting => self.back.grab_focus(),
            _ => self.next.grab_focus(),
        };
        // Nothing is selected then. Of a long address the beginning counts.
        self.text.entry.set_position(match self.service {
            Service::Discord => -1,
            Service::HomeAssistant => 0,
        });
    }

    /// Says right above the token who is going to get it, also if the address does not
    /// fit into its field.
    fn name_secret(&self) {
        let name = token_name(&self.text.entry.text());
        self.secret.name.set_label(&name);
    }

    fn show_buttons(&self) {
        let is_filled =
            |entry: &Entry| !entry.root.get_visible() || !entry.entry.text().trim().is_empty();
        let is_complete = is_filled(&self.text) && is_filled(&self.secret);
        self.next
            .set_sensitive(self.page.get() != Page::Form || is_complete);
    }

    fn announce(&self, text: &str) {
        self.stack
            .announce(text, gtk::AccessibleAnnouncementPriority::Medium);
    }

    fn fill_question(&self, question: &Question) {
        self.text.name.set_label(&question.name);
        let hint = match &question.hint {
            // The guide has just been about it.
            None => fl!("login-id-hint"),
            Some(hint) => hint.clone(),
        };
        self.text.hint.set_label(&hint);
        if let Some(default) = &question.default
            && self.text.entry.text().is_empty()
        {
            self.text.entry.set_text(default);
        }
    }

    fn fill_guide(&self, guide: &Guide) {
        while let Some(child) = self.guide.first_child() {
            self.guide.remove(&child);
        }
        let mut blocks = blocks(&guide.text).into_iter();
        if let Some(Block::Paragraph(title)) = blocks.next() {
            self.dialog.set_title(&title);
        }
        for block in blocks {
            let widget = show_block(&block);
            if let Block::Step(number, text) = &block {
                let texts = widget.last_child().and_downcast::<gtk::Box>();
                if let (Some(page), Some(texts), 1) = (&guide.page, &texts, *number) {
                    texts.append(&self.page_button(page));
                }
                if let (Some(copy), Some(texts)) = (guide.copy, &texts)
                    && let Some(before) = text.strip_suffix(copy)
                {
                    // It stands on the button itself.
                    if let Some(label) = texts.first_child().and_downcast::<gtk::Label>() {
                        label.set_label(before.trim_end());
                    }
                    texts.append(&copy_button(copy));
                }
            }
            self.guide.append(&widget);
        }
    }

    fn page_button(&self, address: &str) -> gtk::Button {
        let content = adw::ButtonContent::builder()
            .label(fl!("login-open-page"))
            .icon_name("adw-external-link-symbolic")
            .build();
        let button = gtk::Button::builder()
            .child(&content)
            .tooltip_text(address)
            .halign(gtk::Align::Start)
            .build();
        let (this, address) = (self.this.clone(), address.to_owned());
        button.connect_clicked(move |button| {
            let window = button.root().and_downcast::<gtk::Window>();
            let (this, launcher) = (this.clone(), gtk::UriLauncher::new(&address));
            glib::spawn_future_local(async move {
                if let Err(error) = launcher.launch_future(window.as_ref()).await
                    && let Some(login) = this.upgrade()
                    && !error.matches(gtk::DialogError::Dismissed)
                {
                    let error = error.to_string();
                    tracing::warn!("{}", fl!("login-page-not-opened", error = error));
                    let toast = adw::Toast::new(&fl!("login-no-browser"));
                    login.toasts.add_toast(toast);
                }
            });
        });
        button
    }
}

/// Copies this text and shows it.
fn copy_button(text: &'static str) -> gtk::Button {
    let content = adw::ButtonContent::builder()
        .label(text)
        .icon_name("edit-copy-symbolic")
        .build();
    let button = gtk::Button::builder()
        .child(&content)
        .tooltip_text(fl!("button-copy"))
        .halign(gtk::Align::Start)
        .css_classes(["copy"])
        .build();
    button.update_property(&[Property::Label(&fl!("login-copy", text = text))]);
    button.connect_clicked(move |button| {
        button.clipboard().set_text(text);
        content.set_icon_name("object-select-symbolic");
        let content = content.clone();
        glib::timeout_add_local_once(COPIED, move || {
            content.set_icon_name("edit-copy-symbolic");
        });
    });
    button
}

/// Steps and points have their number or a dot in front of a column of their own.
fn show_block(block: &Block) -> gtk::Box {
    let (mark, text) = match block {
        Block::Paragraph(text) => (None, text),
        Block::Step(number, text) => (Some(number.to_string()), text),
        Block::Point(text) => (Some("•".to_owned()), text),
    };
    let row = gtk::Box::builder().css_classes(["block"]).build();
    if let Some(mark) = mark {
        let mark = gtk::Label::builder()
            .label(mark)
            .css_classes([match block {
                Block::Step(..) => "number",
                _ => "point",
            }])
            .valign(gtk::Align::Start)
            .build();
        row.append(&mark);
    }
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["texts"])
        .hexpand(true)
        .build();
    texts.append(&wrapping(text));
    row.append(&texts);
    row
}

fn wrapping(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

fn column(class: &str) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["login-page", class])
        .build()
}

impl Entry {
    fn new(entry: &(impl IsA<gtk::Editable> + IsA<gtk::Accessible> + IsA<gtk::Widget>)) -> Self {
        entry.add_css_class("large");
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["question"])
            .build();
        let name = wrapping("");
        name.add_css_class("heading");
        let hint = wrapping("");
        hint.add_css_class("hint");
        let problem = wrapping("");
        problem.add_css_class("reason");
        problem.set_visible(false);
        root.append(&name);
        root.append(entry);
        root.append(&hint);
        root.append(&problem);
        entry.update_relation(&[Relation::LabelledBy(&[name.upcast_ref()])]);
        let entry = entry.clone().upcast::<gtk::Editable>();
        // The window would take Ctrl+Z for its own history, and what has been
        // typed here must not come back.
        entry.set_enable_undo(false);
        Self {
            root,
            name,
            entry,
            hint,
            problem,
        }
    }

    fn mark(&self, problem: Option<&str>) {
        self.problem.set_label(problem.unwrap_or_default());
        self.problem.set_visible(problem.is_some());
        set_class(&self.entry, "error", problem.is_some());
        let state = if problem.is_some() {
            gtk::AccessibleInvalidState::True
        } else {
            gtk::AccessibleInvalidState::False
        };
        self.entry
            .update_state(&[gtk::accessible::State::Invalid(state)]);
    }
}

impl Message {
    fn new() -> Self {
        let title = wrapping("");
        title.set_xalign(0.5);
        title.set_justify(gtk::Justification::Center);
        title.add_css_class("title-2");
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["body"])
            .build();
        let root = column("message");
        root.set_valign(gtk::Align::Center);
        root.append(&title);
        root.append(&body);
        Self { root, title, body }
    }

    /// Plain sentences stand in the middle, steps are easier to read from the
    /// left.
    fn show(&self, title: &str, blocks: &[Block]) {
        self.title.set_label(title);
        while let Some(child) = self.body.first_child() {
            self.body.remove(&child);
        }
        let is_plain = blocks
            .iter()
            .all(|block| matches!(block, Block::Paragraph(_)));
        for block in blocks {
            match block {
                Block::Paragraph(text) if text.is_empty() => {}
                Block::Paragraph(text) if is_plain => {
                    let label = wrapping(text);
                    label.set_xalign(0.5);
                    label.set_justify(gtk::Justification::Center);
                    self.body.append(&label);
                }
                block => self.body.append(&show_block(block)),
            }
        }
        self.body.set_visible(self.body.first_child().is_some());
    }
}
