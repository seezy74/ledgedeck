//! What the area says about each service and about the deck. Knows no widgets.

use super::deck::Deck;
use crate::fl;
use crate::state::{Link, NoLogin};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Discord,
    HomeAssistant,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Self::Discord => "Discord",
            Self::HomeAssistant => "Home Assistant",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Good,
    Busy,
    /// Not set up yet.
    New,
    /// The deck is not running.
    Off,
    Unknown,
    Warning,
    /// Only the user can help.
    Login,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub mark: Mark,
    pub state: String,
    /// What is wrong, or what it is good for.
    pub reason: Option<String>,
    pub button: String,
    /// Signing in is what helps now.
    pub is_urgent: bool,
}

/// `is_set_up` is what the configuration says, and `address` is that of Home
/// Assistant for a sentence, if it is known.
pub fn card(service: Service, deck: Deck, is_set_up: bool, address: Option<&str>) -> Card {
    let quiet = |mark, state, reason: Option<String>| Card {
        mark,
        state,
        reason,
        button: fl!("link-renew"),
        is_urgent: false,
    };
    let no_login = match deck {
        Deck::Running(status) if service == Service::HomeAssistant => status.no_login,
        _ => None,
    };
    if !is_set_up || no_login == Some(NoLogin::Missing) {
        let purpose = match service {
            Service::Discord => fl!("link-new-discord"),
            Service::HomeAssistant => fl!("link-new-home"),
        };
        return Card {
            button: fl!("link-set-up"),
            is_urgent: true,
            ..quiet(Mark::New, fl!("link-new"), Some(purpose))
        };
    }
    let status = match deck {
        Deck::Running(status) => status,
        Deck::Asking => return quiet(Mark::Busy, fl!("link-checking"), None),
        Deck::Stopped => return quiet(Mark::Off, fl!("link-no-deck"), None),
        Deck::Silent => {
            let reason = fl!("link-unknown-hint");
            return quiet(Mark::Unknown, fl!("link-unknown"), Some(reason));
        }
    };
    let link = match service {
        Service::Discord => status.discord,
        Service::HomeAssistant => status.home_assistant,
    };
    match link {
        Link::Online => quiet(Mark::Good, fl!("link-online"), None),
        Link::Connecting => {
            let is_discord = service == Service::Discord;
            let reason = is_discord.then(|| fl!("link-connecting-hint"));
            quiet(Mark::Busy, fl!("link-connecting"), reason)
        }
        Link::Offline => {
            let service = service.name();
            let reason = match address {
                Some(address) => {
                    fl!(
                        "link-offline-hint-address",
                        service = service,
                        address = address
                    )
                }
                None => fl!("link-offline-hint", service = service),
            };
            quiet(Mark::Warning, fl!("link-offline"), Some(reason))
        }
        Link::NeedsLogin => {
            let (state, reason) = if no_login == Some(NoLogin::OtherAddress) {
                let hint = |address: &str| fl!("link-other-address-hint", address = address);
                (fl!("link-other-address"), address.map(hint))
            } else {
                let reason = fl!("link-expired-hint", service = service.name());
                (fl!("link-expired"), Some(reason))
            };
            Card {
                button: fl!("link-sign-in-again"),
                is_urgent: true,
                ..quiet(Mark::Login, state, reason)
            }
        }
    }
}

/// The button for the deck, and whether it is what helps now.
pub fn deck_button(deck: Deck) -> (String, bool) {
    match deck {
        Deck::Stopped => (fl!("deck-start"), true),
        Deck::Silent => (fl!("deck-restart"), true),
        Deck::Asking | Deck::Running(_) => (fl!("deck-restart"), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};
    use crate::ui::status::Status;

    fn running(discord: Link, home_assistant: Link) -> Deck {
        Deck::Running(Status {
            discord,
            home_assistant,
            no_login: None,
        })
    }

    #[test]
    fn every_link_has_its_state_and_its_button() {
        let _german = speak(Language::De);
        for (link, mark, state, button, is_urgent) in [
            (
                Link::Online,
                Mark::Good,
                "Verbunden",
                "Erneut anmelden",
                false,
            ),
            (
                Link::Connecting,
                Mark::Busy,
                "Verbinde …",
                "Erneut anmelden",
                false,
            ),
            (
                Link::Offline,
                Mark::Warning,
                "Nicht erreichbar",
                "Erneut anmelden",
                false,
            ),
            (
                Link::NeedsLogin,
                Mark::Login,
                "Anmeldung abgelaufen",
                "Neu anmelden",
                true,
            ),
        ] {
            // The other service is in another state.
            let other = if link == Link::Online {
                Link::Offline
            } else {
                Link::Online
            };
            for (service, deck) in [
                (Service::Discord, running(link, other)),
                (Service::HomeAssistant, running(other, link)),
            ] {
                let card = card(service, deck, true, None);
                assert_eq!(
                    (card.mark, card.state.as_str()),
                    (mark, state),
                    "{service:?}"
                );
                assert_eq!((card.button.as_str(), card.is_urgent), (button, is_urgent));
                // Nothing to explain while everything works.
                if link == Link::Online {
                    assert_eq!(card.reason, None);
                }
                if matches!(link, Link::Offline | Link::NeedsLogin) {
                    assert!(card.reason.is_some(), "{service:?} {link:?}");
                }
            }
        }
        let offline = running(Link::Offline, Link::Offline);
        let card = card(
            Service::HomeAssistant,
            offline,
            true,
            Some("http://ha:8123"),
        );
        assert!(card.reason.unwrap().contains("http://ha:8123"));
    }

    /// It has not expired, and the user should look at the address first.
    #[test]
    fn a_login_for_another_address_says_so() {
        let deck = Deck::Running(Status {
            discord: Link::NeedsLogin,
            home_assistant: Link::NeedsLogin,
            no_login: Some(NoLogin::OtherAddress),
        });
        for (language, state, reason, button) in [
            (
                Language::En,
                "Login is for a different address",
                "now says http://ha. Only sign in again if that is your Home Assistant.",
                "Sign in again",
            ),
            (
                Language::De,
                "Anmeldung für eine andere Adresse",
                "steht jetzt http://ha. Melde dich nur neu an, wenn das dein Home Assistant ist.",
                "Neu anmelden",
            ),
        ] {
            let _language = speak(language);
            let home = card(Service::HomeAssistant, deck, true, Some("http://ha"));
            assert_eq!((home.mark, home.state.as_str()), (Mark::Login, state));
            assert!(home.reason.unwrap().ends_with(reason));
            assert_eq!((home.button.as_str(), home.is_urgent), (button, true));
            // That is none of the other one's business.
            let discord = card(Service::Discord, deck, true, None);
            assert_ne!(discord.state, state);
        }
    }

    /// The address alone is not enough, and nobody has rejected anything.
    #[test]
    fn without_a_token_it_is_not_set_up() {
        let _german = speak(Language::De);
        let deck = Deck::Running(Status {
            discord: Link::NeedsLogin,
            home_assistant: Link::NeedsLogin,
            no_login: Some(NoLogin::Missing),
        });
        let home = |is_set_up| card(Service::HomeAssistant, deck, is_set_up, Some("http://ha"));
        assert_eq!(home(true), home(false));
        assert_eq!(home(true).state, "Noch nicht eingerichtet");
        let discord = card(Service::Discord, deck, true, None);
        assert_eq!(discord.state, "Anmeldung abgelaufen");
    }

    /// The deck says "needs-login" for Discord then, and "offline" for the other.
    #[test]
    fn what_is_not_set_up_says_so_whatever_the_deck_does() {
        let _german = speak(Language::De);
        for deck in [
            running(Link::NeedsLogin, Link::Offline),
            Deck::Stopped,
            Deck::Silent,
            Deck::Asking,
        ] {
            for service in [Service::Discord, Service::HomeAssistant] {
                let card = card(service, deck, false, None);
                assert_eq!(card.state, "Noch nicht eingerichtet");
                assert_eq!((card.button.as_str(), card.is_urgent), ("Einrichten", true));
            }
        }
    }

    #[test]
    fn without_an_answer_no_state_is_made_up() {
        let _german = speak(Language::De);
        for service in [Service::Discord, Service::HomeAssistant] {
            let card = |deck| card(service, deck, true, None);
            assert_eq!(card(Deck::Stopped).state, "Deck läuft nicht");
            assert_eq!(card(Deck::Stopped).mark, Mark::Off);
            let silent = card(Deck::Silent);
            assert_eq!(silent.state, "Zustand unbekannt");
            assert!(silent.reason.unwrap().contains("Starte das Deck neu"));
            assert_eq!(card(Deck::Asking).mark, Mark::Busy);
            for deck in [Deck::Stopped, Deck::Silent, Deck::Asking] {
                assert!(!card(deck).is_urgent);
                assert_eq!(card(deck).button, "Erneut anmelden");
            }
        }
    }

    #[test]
    fn the_deck_is_started_or_restarted() {
        let fine = running(Link::Online, Link::Offline);
        for (language, start, restart) in [
            (Language::En, "Start deck", "Restart deck"),
            (Language::De, "Deck starten", "Deck neu starten"),
        ] {
            let _language = speak(language);
            for (deck, label, is_urgent) in [
                (Deck::Stopped, start, true),
                (Deck::Silent, restart, true),
                (fine, restart, false),
                (Deck::Asking, restart, false),
            ] {
                assert_eq!(deck_button(deck), (label.to_owned(), is_urgent));
            }
        }
    }

    /// Whoever has never signed in cannot do it again.
    #[test]
    fn the_buttons_for_signing_in_say_whether_there_is_a_login() {
        let deck = running(Link::NeedsLogin, Link::Online);
        for service in [Service::Discord, Service::HomeAssistant] {
            assert_eq!(card(service, deck, false, None).button, "Set up");
        }
        let expired = card(Service::Discord, deck, true, None);
        assert_eq!(expired.button, "Sign in again");
        let works = card(Service::HomeAssistant, deck, true, None);
        assert_eq!(works.button, "Renew login");
        let reason = |service, address| {
            let offline = running(Link::Offline, Link::Offline);
            card(service, offline, true, address).reason.unwrap()
        };
        assert_eq!(
            reason(Service::Discord, None),
            "Is Discord running? The deck keeps trying."
        );
        assert_eq!(
            reason(Service::HomeAssistant, Some("http://{x}")),
            "Is Home Assistant running at http://{x}? The deck keeps trying."
        );
    }
}
