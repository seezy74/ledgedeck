use std::os::unix::net::UnixListener as StdListener;
use std::time::Duration;

use ledgedeck::discord::{DiscordCmd, DiscordState, Input, Voice};
use ledgedeck::state::{Event, Integration, Link};
use serde_json::json;
use tokio::time::{Instant, sleep};

use crate::common::discord::{
    CLIENT_ID, Deck, FRAME, FakeDiscord, MemoryStore, PING, PONG, frame, update, voice,
};

const SECOND: Duration = Duration::from_secs(1);
/// After this the deck no longer takes back an opening of the microphone.
const SETTLED: Duration = Duration::from_secs(6);

pub fn link(link: Link) -> DiscordState {
    DiscordState {
        link,
        voice: None,
        pending: false,
        error: false,
    }
}

pub fn online(mute: bool, deaf: bool) -> DiscordState {
    DiscordState {
        link: Link::Online,
        voice: Some(Voice { mute, deaf }),
        pending: false,
        error: false,
    }
}

pub fn pending(mute: bool, deaf: bool) -> DiscordState {
    DiscordState {
        pending: true,
        ..online(mute, deaf)
    }
}

pub fn failed(mute: bool, deaf: bool) -> DiscordState {
    DiscordState {
        error: true,
        ..online(mute, deaf)
    }
}

#[tokio::test(start_paused = true)]
async fn online_is_reported_with_the_first_state_and_not_before() {
    let (deck, discord) = Deck::with_discord().await;
    let mut peer = discord.accept().await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(peer.ready().await, CLIENT_ID);
    assert_eq!(peer.authenticate().await, "access-old");
    peer.subscribe().await;
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    assert!(deck.is_unchanged_for(5 * SECOND).await);
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    let request = peer.expect_set(&json!({ "mute": true })).await;
    peer.answer(&request, voice(true, false)).await;
    peer.idle(62 * SECOND, &voice(true, false)).await;
}

#[tokio::test(start_paused = true)]
async fn without_a_complete_first_state_the_deck_is_never_online() {
    for answer in [None, Some(json!({ "deaf": false })), Some(json!(null))] {
        let (deck, discord) = Deck::with_discord().await;
        let mut peer = discord.accept().await;
        assert_eq!(deck.state().await, link(Link::Connecting));
        peer.ready().await;
        peer.authenticate().await;
        peer.subscribe().await;
        let request = peer.expect("GET_VOICE_SETTINGS").await;
        if let Some(answer) = answer {
            peer.answer(&request, answer).await;
        }
        assert_eq!(deck.state().await, link(Link::Offline));
        assert!(peer.is_closed().await);
    }
}

#[tokio::test(start_paused = true)]
async fn changes_in_discord_arrive_split_or_merged() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    peer.idle(SETTLED, &voice(false, false)).await;
    for byte in update(&voice(true, false)) {
        peer.raw(&[byte]).await;
        tokio::task::yield_now().await;
    }
    assert_eq!(deck.state().await, online(true, false));

    let merged = [update(&voice(true, true)), update(&voice(false, false))].concat();
    peer.raw(&merged).await;
    assert_eq!(deck.state().await, online(true, true));
    assert_eq!(deck.state().await, online(false, false));
}

#[tokio::test(start_paused = true)]
async fn a_change_is_shown_only_after_the_answer() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(request.args, json!({ "mute": true }));
    assert_eq!(deck.state().await, pending(false, false));
    assert!(deck.is_unchanged_for(SECOND).await);
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    // No deadline is left over.
    peer.idle(62 * SECOND, &voice(true, false)).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

#[tokio::test(start_paused = true)]
async fn an_event_confirms_as_well() {
    let (deck, _discord, mut peer) = Deck::online(true, true).await;
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(request.args, json!({ "mute": false, "deaf": false }));
    assert_eq!(deck.state().await, pending(true, true));
    // One of the two is not enough.
    peer.push(&voice(true, false)).await;
    assert_eq!(deck.state().await, pending(true, false));
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
}

#[tokio::test(start_paused = true)]
async fn taps_while_waiting_are_ignored() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    deck.tap_sound();
    deck.tap_sound();
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(request.args, json!({ "deaf": true }));
    assert!(peer.is_left_alone_for(SECOND).await);
    peer.answer(&request, voice(false, true)).await;
    assert_eq!(deck.state().await, pending(false, false));
    assert_eq!(deck.state().await, online(false, true));
    peer.idle(62 * SECOND, &voice(false, true)).await;
}

/// The finger was on its way when the state changed: whoever wants to mute an
/// open microphone must not open one that has just been muted.
#[tokio::test(start_paused = true)]
async fn a_command_for_a_state_that_is_over_does_nothing() {
    let states = [(false, false), (true, false), (false, true), (true, true)];
    for (before, after) in states.iter().flat_map(|b| states.map(|a| (*b, a))) {
        if before == after {
            continue;
        }
        let seen = Voice {
            mute: before.0,
            deaf: before.1,
        };
        for command in [
            DiscordCmd::ToggleMic { seen },
            DiscordCmd::ToggleDeaf { seen },
        ] {
            let (deck, _discord, mut peer) = Deck::online(before.0, before.1).await;
            peer.idle(SETTLED, &voice(before.0, before.1)).await;
            peer.push(&voice(after.0, after.1)).await;
            assert_eq!(deck.state().await, online(after.0, after.1));
            deck.command(command);
            peer.idle(SETTLED, &voice(after.0, after.1)).await;
            assert!(deck.is_unchanged_for(SECOND).await, "{before:?} {after:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn without_confirmation_the_state_is_read_again() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    let begin = Instant::now();
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(deck.state().await, pending(false, false));
    // An answer with other values is news, but no confirmation.
    peer.answer(&request, voice(false, true)).await;
    assert_eq!(deck.state().await, pending(false, true));

    let request = peer.expect("GET_VOICE_SETTINGS").await;
    let waited = begin.elapsed();
    assert!(waited >= 2 * SECOND && waited < 3 * SECOND, "{waited:?}");
    assert_eq!(deck.state().await, failed(false, true));
    assert!(deck.is_unchanged_for(SECOND).await);
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
}

#[tokio::test(start_paused = true)]
async fn a_refused_change_is_an_error() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    peer.reject(&request, 4006, "no").await;
    assert_eq!(deck.state().await, pending(true, false));
    assert_eq!(deck.state().await, failed(true, false));
    peer.expect("GET_VOICE_SETTINGS").await;
}

#[tokio::test(start_paused = true)]
async fn a_discord_that_no_longer_answers_is_a_lost_connection() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    deck.tap_mic();
    peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(deck.state().await, pending(true, false));
    assert_eq!(deck.state().await, failed(true, false));
    let begin = Instant::now();
    assert_eq!(deck.state().await, link(Link::Offline));
    assert_eq!(begin.elapsed().as_secs(), 2);
    peer.expect("GET_VOICE_SETTINGS").await;
    assert!(peer.is_closed().await);
    discord.accept().await.welcome(false, false).await;
}

#[tokio::test(start_paused = true)]
async fn a_silently_hanging_discord_loses_the_state_within_seven_seconds() {
    // Signs of life that say nothing about the microphone do not count.
    for ping in [false, true] {
        let (deck, discord, mut peer) = Deck::online(true, false).await;
        let begin = Instant::now();
        if ping {
            sleep(4 * SECOND).await;
            peer.raw(&frame(PING, "{}")).await;
            assert_eq!(peer.frame().await.0, PONG);
        }
        // Neither pending nor an error on the way.
        assert_eq!(deck.state().await, link(Link::Offline));
        let waited = begin.elapsed();
        assert!(waited > 6 * SECOND, "{waited:?}");
        assert!(waited <= 7 * SECOND + SECOND / 100, "{waited:?}");
        peer.expect("GET_VOICE_SETTINGS").await;
        assert!(peer.is_closed().await);
        assert!(!discord.is_called_within(SECOND * 9 / 10).await);
        discord.accept().await.welcome(false, false).await;
        assert_eq!(deck.state().await, link(Link::Connecting));
        // Open in the meantime: the deck asks for silence again.
        assert_eq!(deck.state().await, pending(false, false));
    }
}

/// A tap delays the next question, but from then on nothing claims to be muted.
#[tokio::test(start_paused = true)]
async fn a_tap_on_a_hanging_discord_loses_the_state_within_nine_seconds() {
    // Right after the last sign of life, just before the next question is due, and
    // while that one waits for its answer.
    for (tenths, lost_after) in [(1, 41), (49, 89), (51, 70), (69, 70)] {
        let (deck, _discord, _peer) = Deck::online(true, false).await;
        let begin = Instant::now();
        sleep(SECOND * tenths / 10).await;
        deck.tap_mic();
        assert_eq!(deck.state().await, pending(true, false));
        let mut state = deck.state().await;
        if state.link == Link::Online {
            assert!(state.error && !state.pending, "{state:?}");
            state = deck.state().await;
        }
        assert_eq!(state, link(Link::Offline));
        let waited = begin.elapsed();
        assert!(
            waited <= SECOND * lost_after / 10 + SECOND / 100,
            "{waited:?}"
        );
        assert!(
            waited >= SECOND * lost_after / 10 - SECOND / 100,
            "{waited:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_without_an_event_is_found_by_the_heartbeat() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    // An event postpones the heartbeat.
    sleep(4 * SECOND).await;
    peer.push(&voice(true, false)).await;
    assert!(peer.is_left_alone_for(SECOND * 49 / 10).await);
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    assert!(deck.is_unchanged_for(SECOND).await);
    peer.answer(&request, voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
}

#[tokio::test(start_paused = true)]
async fn an_idle_connection_stays_online_without_events() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    let state = voice(true, false);
    let time = 602 * SECOND;
    let (heartbeats, unchanged) =
        tokio::join!(peer.idle(time, &state), deck.is_unchanged_for(time));
    assert!(unchanged);
    assert!((115..=120).contains(&heartbeats), "{heartbeats}");
    peer.push(&voice(false, false)).await;
    assert_eq!(deck.state().await, online(false, false));
}

#[tokio::test(start_paused = true)]
async fn a_command_during_a_heartbeat_is_carried_out() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    let heartbeat = peer.expect("GET_VOICE_SETTINGS").await;
    let begin = Instant::now();
    deck.tap_mic();
    let request = peer.expect("SET_VOICE_SETTINGS").await;
    assert_eq!(begin.elapsed().as_millis(), 0);
    assert_eq!(request.args, json!({ "mute": true }));
    assert_eq!(deck.state().await, pending(false, false));
    // Still the state before the change: no confirmation, no error.
    peer.answer(&heartbeat, voice(false, false)).await;
    assert!(deck.is_unchanged_for(SECOND).await);
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    peer.idle(62 * SECOND, &voice(true, false)).await;
    assert!(deck.is_unchanged_for(SECOND).await);
}

/// The rule above all others: never muted while the microphone is open.
#[tokio::test(start_paused = true)]
async fn missing_values_are_never_taken_for_silence() {
    // What Discord said before, the incomplete message, what is known then.
    let cases = [
        (
            (true, false),
            json!({ "mute": false }),
            Some((false, false)),
        ),
        ((true, false), json!({ "deaf": false }), None),
        ((true, true), json!({ "deaf": false }), None),
        ((true, true), json!({ "mute": false }), None),
        ((true, false), json!({}), None),
        ((true, false), json!({ "mute": null, "deaf": "x" }), None),
        ((false, false), json!({ "mute": true }), Some((true, false))),
        ((false, true), json!({ "deaf": true }), Some((false, true))),
        ((false, false), json!({}), Some((false, false))),
    ];
    for ((mute, deaf), message, known) in cases {
        let (deck, _discord, mut peer) = Deck::online(mute, deaf).await;
        peer.idle(SETTLED, &voice(mute, deaf)).await;
        peer.push(&message).await;
        let request = peer.expect("GET_VOICE_SETTINGS").await;
        let expected = match known {
            Some((mute, deaf)) => online(mute, deaf),
            None => link(Link::Connecting),
        };
        if expected == online(mute, deaf) {
            assert!(deck.is_unchanged_for(SECOND).await, "{message}");
        } else {
            assert_eq!(deck.state().await, expected, "{message}");
        }
        peer.answer(&request, voice(true, true)).await;
        assert_eq!(deck.state().await, online(true, true), "{message}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_question_after_missing_values_ends_the_connection() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    // More incomplete messages do not extend the deadline.
    for _ in 0..4 {
        peer.push(&json!({ "mute": true })).await;
        sleep(SECOND * 2 / 5).await;
    }
    assert_eq!(deck.state().await, online(true, false));
    assert_eq!(deck.state().await, link(Link::Offline));
    peer.expect("GET_VOICE_SETTINGS").await;
    assert!(peer.is_closed().await);
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_forgets_state_and_commands() {
    let (deck, discord, peer) = Deck::online(true, false).await;
    drop(peer);
    assert_eq!(deck.state().await, link(Link::Offline));
    deck.tap_mic();

    let begin = Instant::now();
    let mut peer = discord.accept().await;
    assert_eq!(begin.elapsed().as_secs(), 1);
    assert_eq!(deck.state().await, link(Link::Connecting));
    deck.tap_mic();
    peer.ready().await;
    deck.tap_sound();
    peer.authenticate().await;
    peer.subscribe().await;
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    deck.tap_mic();
    sleep(SECOND).await;
    peer.answer(&request, voice(true, false)).await;
    assert_eq!(deck.state().await, online(true, false));
    // The deck's own request, none of the commands.
    let request = peer.expect_set(&json!({ "mute": true })).await;
    peer.answer(&request, voice(true, false)).await;
    peer.idle(62 * SECOND, &voice(true, false)).await;
}

#[tokio::test(start_paused = true)]
async fn a_change_that_was_under_way_is_not_repeated() {
    let (deck, discord, mut peer) = Deck::online(true, false).await;
    deck.tap_mic();
    peer.expect("SET_VOICE_SETTINGS").await;
    drop(peer);
    assert_eq!(deck.state().await, pending(true, false));
    assert_eq!(deck.state().await, link(Link::Offline));
    let mut peer = discord.accept().await;
    peer.welcome(true, false).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(true, false));
    peer.idle(62 * SECOND, &voice(true, false)).await;
}

#[tokio::test(start_paused = true)]
async fn pings_are_answered_and_a_farewell_ends_the_connection() {
    let (deck, _discord, mut peer) = Deck::online(false, false).await;
    peer.raw(&frame(PING, "{\"n\":7}")).await;
    assert_eq!(peer.frame().await, (PONG, json!({ "n": 7 })));
    peer.close(1000).await;
    assert_eq!(deck.state().await, link(Link::Offline));
    assert!(peer.is_closed().await);
}

#[tokio::test(start_paused = true)]
async fn unusable_messages_end_the_connection() {
    let too_long = [FRAME.to_le_bytes(), (1024 * 1024 + 1_u32).to_le_bytes()].concat();
    for bytes in [too_long, frame(FRAME, "{")] {
        let (deck, _discord, mut peer) = Deck::online(true, false).await;
        peer.raw(&bytes).await;
        assert_eq!(deck.state().await, link(Link::Offline));
    }
}

#[tokio::test(start_paused = true)]
async fn a_blocked_discord_is_tried_again_with_growing_delays() {
    let (deck, discord) = Deck::with_discord().await;
    for delay in [1, 2, 4] {
        let mut peer = discord.accept().await;
        assert_eq!(deck.state().await, link(Link::Connecting));
        let begin = Instant::now();
        assert_eq!(deck.state().await, link(Link::Offline));
        assert_eq!(begin.elapsed().as_secs(), 35);
        peer.frame().await;
        assert!(peer.is_closed().await);
        assert!(!discord.is_called_within(delay * SECOND - SECOND / 10).await);
    }
}

#[tokio::test(start_paused = true)]
async fn discord_may_start_later_and_on_another_socket() {
    let deck = Deck::start(MemoryStore::with_tokens("old", 100)).await;
    // Left behind by a Discord that has crashed.
    drop(StdListener::bind(deck.runtime_dir.path().join("discord-ipc-0")).unwrap());
    deck.configure(Some(CLIENT_ID));
    assert_eq!(deck.state().await, link(Link::Offline));
    assert!(deck.is_unchanged_for(100 * SECOND).await);
    let discord = FakeDiscord::start(deck.runtime_dir.path(), 9);
    discord.accept().await.welcome(false, true).await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(false, true));
}

/// After the backend has hung, what it knew may be long over.
#[tokio::test(start_paused = true)]
async fn a_refresh_forgets_the_state_until_discord_says_it_again() {
    let (deck, _discord, mut peer) = Deck::online(true, false).await;
    peer.idle(SETTLED, &voice(true, false)).await;
    deck.input(Input::Refresh);
    assert_eq!(deck.event().await, Event::Anew(Integration::Discord));
    assert_eq!(deck.state().await, link(Link::Connecting));
    // Nothing can be switched meanwhile.
    deck.tap_mic();
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    assert!(peer.is_left_alone_for(SECOND).await);
    peer.answer(&request, voice(true, false)).await;
    // Also if nothing has changed.
    assert_eq!(deck.state().await, online(true, false));

    deck.input(Input::Refresh);
    let request = peer.expect("GET_VOICE_SETTINGS").await;
    peer.answer(&request, voice(false, false)).await;
    assert_eq!(deck.event().await, Event::Anew(Integration::Discord));
    assert_eq!(deck.state().await, link(Link::Connecting));
    assert_eq!(deck.state().await, online(false, false));
}

/// Discord lets only about two connections a minute through.
#[tokio::test(start_paused = true)]
async fn a_refresh_without_a_connection_repeats_the_link_and_starts_nothing_over() {
    let deck = Deck::start(MemoryStore::with_tokens("old", 100)).await;
    // Before the first configuration there is nothing else to say.
    deck.input(Input::Refresh);
    assert_eq!(deck.event().await, Event::Anew(Integration::Discord));
    deck.configure(None);
    assert_eq!(deck.state().await, link(Link::NeedsLogin));
    deck.input(Input::Refresh);
    assert_eq!(deck.event().await, Event::Anew(Integration::Discord));
    assert_eq!(deck.state().await, link(Link::NeedsLogin));

    let discord = deck.discord();
    deck.configure(Some(CLIENT_ID));
    assert_eq!(deck.state().await, link(Link::Offline));
    let mut peer = discord.accept().await;
    assert_eq!(deck.state().await, link(Link::Connecting));
    deck.input(Input::Refresh);
    assert_eq!(deck.event().await, Event::Anew(Integration::Discord));
    assert_eq!(deck.state().await, link(Link::Connecting));
    // Still the same connection.
    peer.welcome(true, false).await;
    assert_eq!(deck.state().await, online(true, false));
}

/// A tap that has waited behind a hanging backend. By now nobody expects that
/// the microphone opens.
#[tokio::test(start_paused = true)]
async fn a_late_command_silences_but_never_opens() {
    for (mute, deaf) in [(false, false), (true, false), (false, true), (true, true)] {
        let seen = Voice { mute, deaf };
        for (command, opens) in [
            (DiscordCmd::ToggleMic { seen }, seen.mic_silent()),
            (DiscordCmd::ToggleDeaf { seen }, seen.deaf),
        ] {
            let (deck, _discord, mut peer) = Deck::online(mute, deaf).await;
            let tapped = Instant::now();
            peer.idle(3 * SECOND, &voice(mute, deaf)).await;
            deck.input(Input::Command(command, tapped));
            let quiet = peer.is_left_alone_for(SECOND).await;
            assert_eq!(quiet, opens, "{command:?}");
        }
    }
}
