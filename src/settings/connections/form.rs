//! The page with the questions. The login asks one after the other and checks
//! each answer, while the user sees all of them at once and may change any of
//! them until they do.

use tokio::sync::oneshot::Sender;

use crate::secrets::Secret;

/// Which answer something is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Text,
    Secret,
}

#[derive(Debug, Default)]
pub struct Form {
    text: Option<Sender<String>>,
    secret: Option<Sender<Option<Secret>>>,
    /// What the login has got for the text.
    given: Option<String>,
    /// Which one was answered last.
    last: Option<Field>,
    /// The user has confirmed what is in the fields.
    is_confirmed: bool,
}

impl Form {
    /// The login wants to know the text, for the first time or again. Returns
    /// whether the user has to do something now.
    pub fn ask(&mut self, reply: Sender<String>, text: &str) -> bool {
        self.secret = None;
        self.text = Some(reply);
        self.answer(text, || unreachable!("asked for the text"))
    }

    /// The same for the secret. `read` is only called if it is needed.
    pub fn ask_secret(
        &mut self,
        reply: Sender<Option<Secret>>,
        text: &str,
        read: impl FnOnce() -> Secret,
    ) -> bool {
        self.secret = Some(reply);
        self.answer(text, read)
    }

    /// The last answer does not do. Returns which one that is.
    pub fn refuse(&mut self) -> Field {
        self.is_confirmed = false;
        self.last.unwrap_or(Field::Text)
    }

    pub fn confirm(&mut self, text: &str, read: impl FnOnce() -> Secret) {
        self.is_confirmed = true;
        self.answer(text, read);
    }

    /// Answers the open question if the user has confirmed, else returns `true`.
    fn answer(&mut self, text: &str, read: impl FnOnce() -> Secret) -> bool {
        if !self.is_confirmed {
            return true;
        }
        // An answer that nobody takes belongs to an attempt that has ended.
        if let Some(reply) = self.text.take() {
            self.given = Some(text.to_owned());
            self.last = Some(Field::Text);
            let _ = reply.send(text.to_owned());
        } else if let Some(reply) = self.secret.take() {
            let is_current = self.given.as_deref() == Some(text);
            self.last = Some(Field::Secret);
            let _ = reply.send(is_current.then(read));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::oneshot::{self, Receiver};

    use super::*;

    /// The fields on the page.
    struct Page {
        form: Form,
        text: String,
        secret: String,
    }

    impl Page {
        fn new(text: &str, secret: &str) -> Self {
            Self {
                form: Form::default(),
                text: text.into(),
                secret: secret.into(),
            }
        }

        fn ask(&mut self) -> (bool, Receiver<String>) {
            let (sender, answer) = oneshot::channel();
            (self.form.ask(sender, &self.text), answer)
        }

        fn ask_secret(&mut self) -> (bool, Receiver<Option<Secret>>) {
            let (sender, answer) = oneshot::channel();
            let read = || Secret::new(self.secret.as_str());
            (self.form.ask_secret(sender, &self.text, read), answer)
        }

        fn confirm(&mut self) {
            let read = || Secret::new(self.secret.as_str());
            self.form.confirm(&self.text, read);
        }
    }

    fn secret(mut answer: Receiver<Option<Secret>>) -> Option<String> {
        let secret = answer.try_recv().unwrap();
        secret.map(|secret| secret.expose().to_owned())
    }

    #[test]
    fn both_answers_are_given_once_the_user_has_confirmed_them() {
        let mut page = Page::new("http://ha", "token");
        let (is_open, mut answer) = page.ask();
        assert!(is_open);
        answer.try_recv().unwrap_err();
        page.confirm();
        assert_eq!(answer.try_recv().unwrap(), "http://ha");
        let (is_open, answer) = page.ask_secret();
        assert!(!is_open);
        assert_eq!(secret(answer).as_deref(), Some("token"));
    }

    #[test]
    fn a_refused_text_is_asked_again_before_the_secret() {
        let mut page = Page::new("ha", "token");
        let _first = page.ask();
        page.confirm();
        assert_eq!(page.form.refuse(), Field::Text);
        let (is_open, mut answer) = page.ask();
        assert!(is_open);
        page.text = "http://ha".into();
        page.confirm();
        assert_eq!(answer.try_recv().unwrap(), "http://ha");
        assert_eq!(secret(page.ask_secret().1).as_deref(), Some("token"));
    }

    #[test]
    fn a_refused_secret_is_asked_again_alone() {
        let mut page = Page::new("http://ha", "zwei teile");
        let _first = page.ask();
        page.confirm();
        let _second = page.ask_secret();
        assert_eq!(page.form.refuse(), Field::Secret);
        let (is_open, answer) = page.ask_secret();
        assert!(is_open);
        page.secret = "token".into();
        page.confirm();
        assert_eq!(secret(answer).as_deref(), Some("token"));
    }

    /// The login has the first address already and would go on with it.
    #[test]
    fn changing_the_text_after_a_refused_secret_counts() {
        let mut page = Page::new("http://alt", "zwei teile");
        let _first = page.ask();
        page.confirm();
        let _second = page.ask_secret();
        page.form.refuse();
        let (_, answer) = page.ask_secret();
        page.text = "http://neu".into();
        page.secret = "token".into();
        page.confirm();
        assert_eq!(secret(answer), None);
        let (is_open, mut answer) = page.ask();
        assert!(!is_open);
        assert_eq!(answer.try_recv().unwrap(), "http://neu");
        assert_eq!(secret(page.ask_secret().1).as_deref(), Some("token"));
    }
}
