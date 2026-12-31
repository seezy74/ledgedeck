//! Protection against a microphone that is open although it was meant to be
//! silent. Everything here only ever goes towards silence.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use async_channel::Sender;
use serde_json::{Value, json};
use tempfile::NamedTempFile;
use tokio::task;

use super::rpc;
use super::{Voice, VoicePatch};
use crate::fl;

/// Brings back the silence of the last confirmed state if the microphone is open
/// after connecting. The sound stays as it is, also if it was off before.
pub fn on_connect(last: Option<Voice>, now: Voice) -> Option<VoicePatch> {
    let lost = last.is_some_and(Voice::mic_silent) && !now.mic_silent();
    lost.then_some(VoicePatch {
        mute: Some(true),
        deaf: None,
    })
}

/// Says a silent state back to Discord, which may remember other values of this
/// application and change to them. Names only what is silent: nothing is known
/// about what Discord makes of `mute` while deafened.
pub fn affirm(now: Voice) -> Option<VoicePatch> {
    now.mic_silent().then_some(VoicePatch {
        mute: now.mute.then_some(true),
        deaf: now.deaf.then_some(true),
    })
}

/// `$XDG_STATE_HOME/ledgedeck/voice.json`, falling back to `~/.local/state`.
pub fn default_path(xdg_state_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = xdg_state_home
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".local/state")))?;
    Some(base.join("ledgedeck/voice.json"))
}

/// `None` as well if the file is damaged.
pub fn load(path: &Path) -> Option<Voice> {
    let content: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let VoicePatch { mute, deaf } = rpc::settings(&content);
    Some(Voice {
        mute: mute?,
        deaf: deaf?,
    })
}

/// A reader sees either the old or the new content, whenever the deck ends.
pub fn save(path: &Path, voice: Voice) -> io::Result<()> {
    let directory = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(directory)?;
    let content = json!({ "mute": voice.mute, "deaf": voice.deaf });
    let mut file = NamedTempFile::new_in(directory)?;
    file.write_all(content.to_string().as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

/// The last state Discord has confirmed, across connections and restarts.
#[derive(Debug)]
pub struct Memory {
    last: Option<Voice>,
    changes: Sender<Voice>,
    /// `last` is not on the disk. The next confirmation tries again.
    failed: Arc<AtomicBool>,
}

impl Memory {
    /// The future does the writing. It ends once the memory is gone and
    /// everything is written.
    pub fn open(path: PathBuf) -> (Self, impl Future<Output = ()>) {
        let last = load(&path);
        let (changes, receiver) = async_channel::unbounded();
        let failed = Arc::new(AtomicBool::new(false));
        let result = failed.clone();
        let writing = async move {
            // There may be an attempt every few seconds.
            let mut logged = None;
            while let Ok(mut voice) = receiver.recv().await {
                while let Ok(newer) = receiver.try_recv() {
                    voice = newer;
                }
                let path = path.clone();
                let saved = task::spawn_blocking(move || save(&path, voice)).await;
                let error = saved.unwrap_or_else(|error| Err(error.into())).err();
                result.store(error.is_some(), Relaxed);
                let kind = error.as_ref().map(io::Error::kind);
                if let Some(error) = error
                    && logged != kind
                {
                    let error = error.to_string();
                    tracing::warn!("{}", fl!("discord-mic-not-saved", error = error));
                }
                logged = kind;
            }
        };
        let memory = Self {
            last,
            changes,
            failed,
        };
        (memory, writing)
    }

    pub fn last(&self) -> Option<Voice> {
        self.last
    }

    /// To be called with every confirmed state, whether it is new or not.
    pub fn keep(&mut self, voice: Voice) {
        if self.failed.swap(false, Relaxed) || self.last != Some(voice) {
            self.last = Some(voice);
            // Unbounded, and closed only together with this memory.
            let _ = self.changes.try_send(voice);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn voice(mute: bool, deaf: bool) -> Voice {
        Voice { mute, deaf }
    }

    const ALL: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

    /// Every last state, also none, with every current one.
    fn all() -> Vec<(Option<Voice>, Voice)> {
        let now = ALL.map(|(mute, deaf)| voice(mute, deaf));
        let last = now.map(Some).into_iter().chain([None]);
        last.flat_map(|last| now.map(|now| (last, now))).collect()
    }

    #[test]
    fn an_open_microphone_is_muted_if_it_was_silent_and_nothing_else() {
        let mute = VoicePatch {
            mute: Some(true),
            deaf: None,
        };
        let mut restored = 0;
        for (last, now) in all() {
            let patch = on_connect(last, now);
            let expected = last.is_some_and(Voice::mic_silent) && !now.mic_silent();
            assert_eq!(patch, expected.then_some(mute), "{last:?} {now:?}");
            restored += usize::from(patch.is_some());
        }
        // Muted, deafened or both before, and open now.
        assert_eq!(restored, 3);
    }

    #[test]
    fn a_silent_state_is_affirmed_as_it_is() {
        let patch = |mute, deaf| Some(VoicePatch { mute, deaf });
        assert_eq!(affirm(voice(false, false)), None);
        assert_eq!(affirm(voice(true, false)), patch(Some(true), None));
        assert_eq!(affirm(voice(false, true)), patch(None, Some(true)));
        assert_eq!(affirm(voice(true, true)), patch(Some(true), Some(true)));
    }

    #[test]
    fn every_state_survives_and_replaces_the_previous_one() {
        let directory = tempfile::tempdir().unwrap();
        // The directories do not exist yet.
        let path = directory.path().join("state/ledgedeck/voice.json");
        assert_eq!(load(&path), None);
        for (mute, deaf) in ALL {
            save(&path, voice(mute, deaf)).unwrap();
            assert_eq!(load(&path), Some(voice(mute, deaf)));
        }
        // No temporary file is left behind.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    /// Such as one that a deck has left behind when it was killed.
    #[test]
    fn something_in_the_place_of_a_temporary_file_does_not_matter() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.json");
        for name in ["voice.new", "voice.tmp", "voice.json.new", "voice.json.tmp"] {
            fs::create_dir(directory.path().join(name)).unwrap();
        }
        save(&path, voice(true, false)).unwrap();
        assert_eq!(load(&path), Some(voice(true, false)));
    }

    #[test]
    fn a_damaged_file_says_nothing_and_can_be_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.json");
        for text in [
            "",
            "{",
            "null",
            "[true, true]",
            "{\"mute\":true}",
            "{\"mute\":1,\"deaf\":false}",
            "{\"mute\":true,\"deaf\":false",
            "{\"mute\":true,\"deaf\":false}x",
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), None, "{text}");
        }
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(load(&path), None);
        save(&path, voice(true, false)).unwrap();
        assert_eq!(load(&path), Some(voice(true, false)));
    }

    #[test]
    fn saving_can_fail() {
        let directory = tempfile::tempdir().unwrap();
        let blocked = directory.path().join("file");
        fs::write(&blocked, "").unwrap();
        assert!(save(&blocked.join("voice.json"), voice(true, false)).is_err());
    }

    #[test]
    fn default_path_prefers_an_absolute_xdg_directory() {
        let path = |xdg: Option<&str>| {
            default_path(xdg.map(PathBuf::from), Some(PathBuf::from("/home/u")))
        };
        assert_eq!(path(Some("/x")), Some("/x/ledgedeck/voice.json".into()));
        let fallback = Some("/home/u/.local/state/ledgedeck/voice.json".into());
        assert_eq!(path(Some("relative")), fallback);
        assert_eq!(path(None), fallback);
        assert_eq!(default_path(None, None), None);
    }
}
