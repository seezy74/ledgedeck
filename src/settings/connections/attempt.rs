//! One attempt to sign in, on a thread of its own. It asks the window for what
//! it needs, and the window can end it at any time without a trace.

use std::future::pending;
use std::io;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, bail};
use async_channel::{Receiver, Sender};
use tokio::runtime;
use tokio::sync::oneshot;

use crate::config::SessionBackup;
use crate::dialogue::{Dialogue, Guide, Question, aborted};
use crate::secrets::Secret;
use crate::ui;

/// How long closing the window waits for a login that is just being stored.
const PATIENCE: Duration = Duration::from_secs(3);

/// What the window has to do next. A question is answered by its sender; the
/// attempt ends if that is dropped.
#[derive(Debug)]
pub enum Step {
    Explain(Guide, oneshot::Sender<()>),
    Ask(Question, oneshot::Sender<String>),
    /// Nothing as the answer brings the question before this one again.
    AskSecret(oneshot::Sender<Option<Secret>>),
    /// Why the last answer does not do. The question follows once more.
    Refuse(String),
    /// The secret is wrong and not worth keeping.
    RejectSecret,
    Wait(String),
    /// Everything is checked and is being stored. There is no way back any more.
    Store,
    /// The last step: what there is to say about the result, or what has gone
    /// wrong.
    Done(Result<String, String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Cancelled,
    /// Keyring and configuration belong together, so nothing comes between.
    Storing,
}

/// The attempt as the window has it. Dropping it cancels it.
#[derive(Debug)]
pub struct Attempt {
    phase: Arc<Mutex<Phase>>,
    /// Tells the thread by being dropped.
    alive: Option<oneshot::Sender<()>>,
    /// Fails as soon as the thread has ended.
    ended: mpsc::Receiver<()>,
}

/// The window as the attempt has it.
#[derive(Debug)]
pub struct Remote {
    steps: Sender<Step>,
    phase: Arc<Mutex<Phase>>,
    finished: String,
    /// That of the window. The login makes it if the window has not yet.
    pub backup: Option<SessionBackup>,
}

impl Attempt {
    /// `login` returns what the running deck has to know, and `tell` tells it.
    pub fn start(
        login: impl AsyncFnOnce(&mut Remote) -> anyhow::Result<String> + Send + 'static,
        tell: impl FnOnce(&str) -> anyhow::Result<bool> + Send + 'static,
    ) -> io::Result<(Self, Receiver<Step>)> {
        let phase = Arc::new(Mutex::new(Phase::Open));
        let (steps, receiver) = async_channel::unbounded();
        let (alive, dropped) = oneshot::channel::<()>();
        let (running, ended) = mpsc::channel::<()>();
        let mut remote = Remote {
            steps,
            phase: phase.clone(),
            finished: String::new(),
            backup: None,
        };
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        thread::Builder::new().name("login".into()).spawn(move || {
            let _running = running;
            let shared = remote.phase.clone();
            let result = runtime.block_on(async {
                let cancelled = async {
                    let _ = dropped.await;
                    if *lock(&shared) == Phase::Storing {
                        pending::<()>().await;
                    }
                };
                tokio::select! {
                    biased;
                    () = cancelled => None,
                    result = login(&mut remote) => Some(result),
                }
            });
            // Looking up a name cannot be interrupted, but nobody waits for it.
            runtime.shutdown_background();
            if let Some(result) = result {
                let result = match result {
                    Ok(subject) => {
                        let told = ui::about_login(tell(&subject));
                        Ok(format!("{}\n{told}", remote.finished))
                    }
                    Err(error) => Err(format!("{error:#}")),
                };
                // Nobody listens if the window has been closed meanwhile.
                let _ = remote.steps.try_send(Step::Done(result));
            }
        })?;
        let attempt = Self {
            phase,
            alive: Some(alive),
            ended,
        };
        Ok((attempt, receiver))
    }

    /// Closes all connections and changes nothing. `false` if it is too late,
    /// because the login is being stored or has been: then it goes on to the end.
    pub fn cancel(&mut self) -> bool {
        let mut phase = lock(&self.phase);
        if *phase == Phase::Storing {
            return false;
        }
        *phase = Phase::Cancelled;
        self.alive = None;
        true
    }

    /// The same for when the program is about to end. Waits a moment if it is too
    /// late to cancel.
    pub fn end(mut self) {
        if !self.cancel() {
            let _ = self.ended.recv_timeout(PATIENCE);
        }
    }
}

fn lock(phase: &Mutex<Phase>) -> MutexGuard<'_, Phase> {
    phase.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Remote {
    fn send(&self, step: Step) -> anyhow::Result<()> {
        self.steps.try_send(step).ok().with_context(aborted)
    }
}

impl Dialogue for Remote {
    async fn explain(&mut self, guide: &Guide) -> anyhow::Result<()> {
        let (sender, answer) = oneshot::channel();
        self.send(Step::Explain(guide.clone(), sender))?;
        answer.await.with_context(aborted)
    }

    async fn ask(&mut self, question: &Question) -> anyhow::Result<String> {
        let (sender, answer) = oneshot::channel();
        self.send(Step::Ask(question.clone(), sender))?;
        answer.await.with_context(aborted)
    }

    async fn ask_secret(&mut self, _name: &str) -> anyhow::Result<Option<Secret>> {
        let (sender, answer) = oneshot::channel();
        self.send(Step::AskSecret(sender))?;
        answer.await.with_context(aborted)
    }

    fn refuse(&mut self, reason: &str) -> anyhow::Result<()> {
        self.send(Step::Refuse(reason.to_owned()))
    }

    fn reject_secret(&mut self) {
        // Nobody listens if the window has been closed meanwhile.
        let _ = self.send(Step::RejectSecret);
    }

    fn wait(&mut self, message: &str) -> anyhow::Result<()> {
        self.send(Step::Wait(message.to_owned()))
    }

    fn store(&mut self) -> anyhow::Result<()> {
        let mut phase = lock(&self.phase);
        if *phase == Phase::Cancelled {
            bail!(aborted());
        }
        *phase = Phase::Storing;
        drop(phase);
        // Goes on even if the window has been closed meanwhile.
        let _ = self.send(Step::Store);
        Ok(())
    }

    fn finish(&mut self, message: &str) -> anyhow::Result<()> {
        self.finished = message.to_owned();
        Ok(())
    }

    fn session_backup(&self) -> Option<SessionBackup> {
        self.backup.clone()
    }

    fn wording<T>(&self, _terminal: T, window: T) -> T {
        window
    }
}
