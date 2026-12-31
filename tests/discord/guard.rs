//! The microphone protection: only ever towards silence, and never a word of
//! silence that Discord has not confirmed.

use std::fs;
use std::time::Duration;

use ledgedeck::discord::{DiscordCmd, DiscordState, Voice};
use ledgedeck::state::Link;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use super::client::{failed, link, online, pending};
use crate::common::discord::{CLIENT_ID, Deck, FakeDiscord, Peer, voice};

const SECOND: Duration = Duration::from_secs(1);

fn mute() -> Value {
    json!({ "mute": true })
}

/// Connected to a Discord that is in the state `now`, after a deck has saved
/// `last`. The first state has been read and nothing else has happened yet.
async fn returning(last: (bool, bool), now: (bool, bool)) -> (Deck, FakeDiscord, Peer) {
    let deck = Deck::with_saved(last.0, last.1).await;
    let discord = deck.discord();
    deck.configure(Some(CLIENT_ID));
    let mut peer = discord.accept().await;
    peer.greet(now.0, now.1).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    (deck, discord, peer)
}

const ALL: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

/// Whatever was saved: a silent state is kept as it is, in both fields.
#[tokio::test(start_paused = true)]
async fn a_silent_state_is_affirmed_exactly_as_it_is() {
    for last in ALL {
        for (now, args) in [
            ((true, false), json!({ "mute": true })),
            ((false, true), json!({ "deaf": true })),
            ((true, true), json!({ "mute": true, "deaf": true })),
        ] {
            let (deck, _discord, mut peer) = returning(last, now).await;
            let request = peer.expect_set(&args).await;
            // Discord has confirmed the silence already.
            assert_eq!(deck.state().await, online(now.0, now.1));
            peer.answer(&request, voice(now.0, now.1)).await;
            peer.idle(62 * SECOND, &voice(now.0, now.1)).await;
            assert!(deck.is_unchanged_for(SECOND).await);
            deck.has_saved(now.0, now.1).await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_open_microphone_is_left_alone() {
    let (deck, _discord, mut peer) = returning((false, false), (false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
    peer.idle(62 * SECOND, &voice(false, false)).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

/// The sound stays on, even if it was off before.
#[tokio::test(start_paused = true)]
async fn only_the_microphone_is_restored_and_not_claimed_before_it_is_confirmed() {
    for last in [(true, false), (false, true), (true, true)] {
        let (deck, _discord, mut peer) = returning(last, (false, false)).await;
        let request = peer.expect_set(&mute()).await;
        assert_eq!(deck.state().await, pending(false, false));
        assert!(deck.is_unchanged_for(SECOND).await);
        peer.answer(&request, voice(true, false)).await;
        assert_eq!(deck.state().await, online(true, false));
        deck.has_saved(true, false).await;
        // Nothing more is sent: the restoration has affirmed itself.
        peer.idle(62 * SECOND, &voice(true, false)).await;
    }
}

/// Silent only through the sound: opening counts all the same.
#[tokio::test(start_paused = true)]
async fn an_undeafening_that_opens_the_microphone_is_taken_back() {
    let (deck, _discord, mut peer) = Deck::online(false, true).await;
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, pending(false, false));
    let request = peer.expect_set(&mute()).await;
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));

    // Muted as well: the sound comes back and the microphone stays silent.
    let (deck, _discord, mut peer) = Deck::online(true, true).await;
    peer.push(&voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    peer.idle(62 * SECOND, &voice(true, false)).await;
}

/// The microphone is left as the user had it before deafening.
#[tokio::test(start_paused = true)]
async fn undeafening_later_opens_the_microphone_again() {
    let (deck, _discord, mut peer) = Deck::online(false, true).await;
    peer.idle(6 * SECOND, &voice(false, true)).await;
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
    peer.idle(62 * SECOND, &voice(false, false)).await;
}

/// Discord sticks to its open microphone: one more attempt, then the truth.
#[tokio::test(start_paused = true)]
async fn a_failed_restoration_ends_with_an_open_microphone_on_the_deck() {
    let (deck, discord, mut peer) = returning((true, false), (false, false)).await;
    for _ in 0..2 {
        peer.expect_set(&mute()).await;
        assert_eq!(deck.state().await, pending(false, false));
        let request = peer.expect("GET_VOICE_SETTINGS").await;
        assert_eq!(deck.state().await, failed(false, false));
        peer.answer(&request, voice(false, false)).await;
    }
    assert_eq!(deck.state().await, online(false, false));
    peer.idle(62 * SECOND, &voice(false, false)).await;
    // Nobody has agreed to it, so the next connection tries again.
    assert_eq!(
        deck.saved(),
        Some(Voice {
            mute: true,
            deaf: false
        })
    );
    drop(peer);
    let mut peer = discord.accept().await;
    peer.greet(false, false).await;
    peer.expect_set(&mute()).await;
}

#[tokio::test(start_paused = true)]
async fn an_unasked_opening_after_connecting_is_taken_back_once() {
    for seconds in [0, 4] {
        let (deck, _discord, mut peer) = Deck::online(true, false).await;
        sleep(seconds * SECOND).await;
        peer.push(&voice(false, false)).await;
        // The microphone is open now, and that is what the deck knows.
        assert_eq!(deck.state().await, pending(false, false));
        let request = peer.expect_set(&mute()).await;
        assert!(deck.is_unchanged_for(SECOND / 2).await);
        peer.answer(&request, voice(true, false)).await;
        assert_eq!(deck.state().await, online(true, false));
        assert_eq!(
            deck.saved(),
            Some(Voice {
                mute: true,
                deaf: false
            })
        );

        // The second time it is the user.
        peer.push(&voice(false, false)).await;
        assert_eq!(deck.state().await, online(false, false));
        peer.idle(62 * SECOND, &voice(false, false)).await;
        deck.has_saved(false, false).await;
    }
}

#[tokio::test(start_paused = true)]
async fn an_opening_after_five_seconds_is_the_will_of_the_user() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    peer.idle(SECOND * 51 / 10, &voice(true, false)).await;
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
    peer.idle(62 * SECOND, &voice(false, false)).await;
}

#[tokio::test(start_paused = true)]
async fn a_command_ends_the_protection() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    deck.tap_mic();
    let request = peer.expect_set(&json!({ "mute": false })).await;
    assert_eq!(deck.state().await, pending(true, false));
    peer.answer(&request, voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
    deck.has_saved(false, false).await;

    peer.push(&voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
    peer.idle(62 * SECOND, &voice(false, false)).await;
}

#[tokio::test(start_paused = true)]
async fn an_outdated_command_does_not_end_the_protection() {
    let open = Voice {
        mute: false,
        deaf: false,
    };
    for command in [
        DiscordCmd::ToggleMic { seen: open },
        DiscordCmd::ToggleDeaf { seen: open },
    ] {
        let (deck, _discord, mut peer) = Deck::online(true, false).await;
        deck.command(command);
        assert!(peer.is_left_alone_for(SECOND).await);
        peer.push(&voice(false, false)).await;
        assert_eq!(deck.state().await, pending(false, false));
        peer.expect_set(&mute()).await;
    }

    // Neither does it settle for a restoration that has failed.
    let (deck, _discord, mut peer) = returning((true, false), (false, false)).await;
    peer.expect_set(&mute()).await;
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    deck.command(DiscordCmd::ToggleMic {
        seen: Voice {
            mute: true,
            deaf: false,
        },
    });
    assert!(peer.is_left_alone_for(SECOND).await);
    peer.answer(&request, voice(false, false)).await;
    peer.expect_set(&mute()).await;
    assert_eq!(
        deck.saved(),
        Some(Voice {
            mute: true,
            deaf: false
        })
    );
}

/// The silence ended while the deck did not know the state.
#[tokio::test(start_paused = true)]
async fn an_opening_hidden_by_missing_values_is_taken_back_as_well() {
    let (deck, _discord, mut peer) = Deck::online(true, true).await;
    peer.push(&json!({ "deaf": false })).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(false, false)).await;
    peer.expect_set(&mute()).await;
    assert_eq!(deck.state().await, pending(false, false));

    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    peer.push(&json!({ "mute": false })).await;
    peer.expect_set(&mute()).await;
    assert_eq!(deck.state().await, pending(false, false));
    peer.expect("GET_VOICE_SETTINGS").await;
}

/// Discord reports the current state and then changes to the value it has
/// remembered for this application, before it has read the deck's request.
#[tokio::test(start_paused = true)]
async fn a_swap_to_a_remembered_value_does_not_stay() {
    for (now, args) in [
        ((true, false), mute()),
        ((false, true), json!({ "deaf": true })),
    ] {
        let (deck, _discord, mut peer) = returning((false, false), now).await;
        let affirmation = peer.expect_set(&args).await;
        peer.push(&voice(false, false)).await;
        assert_eq!(deck.state().await, online(now.0, now.1));
        assert_eq!(deck.state().await, pending(false, false));
        let correction = peer.expect_set(&mute()).await;
        peer.answer(&affirmation, voice(true, now.1)).await;
        peer.answer(&correction, voice(true, now.1)).await;
        assert_eq!(deck.state().await, online(true, now.1));
        peer.idle(62 * SECOND, &voice(true, now.1)).await;
        assert!(deck.is_unchanged_for(SECOND).await);
    }
}

#[tokio::test(start_paused = true)]
async fn every_connection_is_protected_anew() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    for _ in 0..2 {
        peer.push(&voice(false, false)).await;
        assert_eq!(deck.state().await, pending(false, false));
        let request = peer.expect_set(&mute()).await;
        peer.answer(&request, voice(true, false)).await;
        assert_eq!(deck.state().await, online(true, false));
        drop(peer);
        assert_eq!(deck.state().await, link(Link::Offline));
        peer = discord.accept().await;
        peer.welcome(true, false).await;
        assert_eq!(deck.state().await, link(Link::Connecting));
        assert_eq!(deck.state().await, online(true, false));
    }
}

#[tokio::test(start_paused = true)]
async fn killed_before_the_restoration_is_confirmed_the_next_deck_restores() {
    let (deck, discord, mut peer) = returning((true, false), (false, false)).await;
    peer.expect_set(&mute()).await;
    assert_eq!(deck.state().await, pending(false, false));
    // Discord says once more that the microphone is open, and it is not saved.
    peer.push(&voice(false, false)).await;
    sleep(SECOND).await;
    let deck = deck.killed_and_restarted().await;
    assert!(peer.is_closed().await);
    let mut peer = discord.accept().await;
    peer.greet(false, false).await;
    let request = peer.expect_set(&mute()).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, pending(false, false));
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
}

#[tokio::test(start_paused = true)]
async fn killed_before_a_correction_is_confirmed_the_next_deck_restores() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    deck.has_saved(true, false).await;
    peer.push(&voice(false, false)).await;
    peer.expect_set(&mute()).await;
    let _deck = deck.killed_and_restarted().await;
    let mut peer = discord.accept().await;
    peer.greet(false, false).await;
    peer.expect_set(&mute()).await;
}

/// The unmuting has reached Discord, but nobody has seen it confirmed.
#[tokio::test(start_paused = true)]
async fn killed_before_the_unmuting_is_confirmed_the_next_deck_mutes() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    deck.has_saved(true, false).await;
    deck.tap_mic();
    peer.expect_set(&json!({ "mute": false })).await;
    let _deck = deck.killed_and_restarted().await;
    let mut peer = discord.accept().await;
    peer.greet(false, false).await;
    peer.expect_set(&mute()).await;
}

#[tokio::test(start_paused = true)]
async fn killed_while_muted_the_microphone_stays_muted() {
    let (deck, discord, mut peer) = Deck::online(false, false).await;
    deck.has_saved(false, false).await;
    deck.tap_mic();
    let request = peer.expect_set(&mute()).await;
    peer.answer(&request, voice(true, false)).await;
    deck.has_saved(true, false).await;
    let deck = deck.killed_and_restarted().await;
    let mut peer = discord.accept().await;
    peer.welcome(true, false).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(true, false));
}

#[tokio::test(start_paused = true)]
async fn only_confirmed_changes_are_saved() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    deck.has_saved(false, false).await;
    for (muted, deaf) in [(true, false), (true, true), (false, true)] {
        peer.push(&voice(muted, deaf)).await;
        deck.has_saved(muted, deaf).await;
    }
    // Nothing new, nothing written.
    fs::remove_file(&deck.voice_file).unwrap();
    peer.idle(62 * SECOND, &voice(false, true)).await;
    assert_eq!(deck.saved(), None);
}

#[tokio::test(start_paused = true)]
async fn an_unknown_state_does_not_replace_the_saved_one() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    deck.has_saved(true, false).await;
    peer.push(&json!({ "deaf": false })).await;
    while deck.state().await.voice.is_some() {}
    // No answer: the connection is lost as well.
    while deck.state().await != link(Link::Offline) {}
    sleep(SECOND / 2).await;
    assert_eq!(
        deck.saved(),
        Some(Voice {
            mute: true,
            deaf: false
        })
    );
}

#[tokio::test(start_paused = true)]
async fn an_unwritable_file_is_harmless() {
    let (deck, _discord) = Deck::with_discord().await;
    fs::write(deck.voice_file.parent().unwrap(), "in the way").unwrap();
    let mut peer = _discord.accept().await;
    peer.welcome(true, false).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(true, false));
    peer.push(&voice(true, true)).await;
    assert_eq!(deck.state().await, online(true, true));
    peer.idle(62 * SECOND, &voice(true, true)).await;

    // As soon as it works, the next heartbeat saves the state.
    fs::remove_file(deck.voice_file.parent().unwrap()).unwrap();
    peer.idle(6 * SECOND, &voice(true, true)).await;
    deck.has_saved(true, true).await;
    // Once is enough.
    fs::remove_file(&deck.voice_file).unwrap();
    peer.idle(62 * SECOND, &voice(true, true)).await;
    assert_eq!(deck.saved(), None);
}

#[tokio::test(start_paused = true)]
async fn a_slow_ready_is_waited_for_with_a_single_connection() {
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    let begin = Instant::now();
    assert!(!discord.is_called_within(30 * SECOND).await);
    peer.welcome(true, false).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(true, false));
    assert_eq!(begin.elapsed().as_secs(), 30);
}

/// Otherwise the last "muted" would stay on the deck for ever.
#[tokio::test(start_paused = true)]
async fn an_integration_that_breaks_down_reports_the_end() {
    let (deck, _discord, _peer) = Deck::online(true, false).await;
    deck.abort();
    let last: DiscordState = deck.state().await;
    assert_eq!(last, link(Link::Offline));
}
