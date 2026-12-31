//! What happens to keys and pages, without any widgets. A function that changes
//! the configuration leaves it alone if it returns a reason.

use std::iter;
use std::ops::Range;

use crate::config::{Action, Config, Key, MAX_KEYS, MAX_NAME, Page};
use crate::fl;
use crate::settings::title::named;

pub const COLUMNS: usize = 6;
pub const ROWS: usize = MAX_KEYS / COLUMNS;

/// A key by its page and its number there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    pub page: usize,
    pub key: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// What a key becomes or how a new one begins.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub label: String,
    pub icon: String,
    pub action: Action,
    /// The command was typed, so label and icon are only a guess.
    pub is_typed: bool,
}

/// Where an arrow key leads from one of `count` places.
pub fn step(count: usize, from: usize, direction: Direction) -> usize {
    let last = count.saturating_sub(1);
    match direction {
        Direction::Left => from.saturating_sub(1),
        Direction::Right => (from + 1).min(last),
        Direction::Up => from.checked_sub(COLUMNS).unwrap_or(from),
        Direction::Down if from / COLUMNS < last / COLUMNS => (from + COLUMNS).min(last),
        Direction::Down => from,
    }
}

pub fn key(config: &Config, place: Place) -> Option<&Key> {
    config.pages.get(place.page)?.keys.get(place.key)
}

/// The page if it can take one more key.
fn room_on(config: &mut Config, page: usize) -> Result<&mut Page, String> {
    let page = config.pages.get_mut(page).ok_or_else(|| fl!("page-gone"))?;
    if page.keys.len() >= MAX_KEYS {
        return Err(named!("page-full", &page.name, most = MAX_KEYS));
    }
    Ok(page)
}

/// Adds a key at the end of the page.
pub fn add_key(config: &mut Config, page: usize, choice: Choice) -> Result<Place, String> {
    let page_with_room = room_on(config, page)?;
    page_with_room.keys.push(Key {
        label: choice.label,
        icon: choice.icon,
        hold: false,
        action: choice.action,
    });
    let key = page_with_room.keys.len() - 1;
    Ok(Place { page, key })
}

/// The same for a page that was chosen when the configuration was still `seen`.
/// It may have changed outside since.
pub fn add_key_since(
    config: &mut Config,
    seen: &Config,
    page: usize,
    choice: Choice,
) -> Result<Place, String> {
    let page = follow_page(&seen.pages, &config.pages, page).ok_or_else(|| fl!("page-changed"))?;
    add_key(config, page, choice)
}

/// Changes a key that was chosen when the configuration was still `seen`.
pub fn change_key_since(
    config: &mut Config,
    seen: &Config,
    place: Place,
    change: impl FnOnce(&mut Key),
) -> Result<Place, String> {
    let before = key(seen, place);
    let place = follow(seen, config, place).ok_or_else(|| fl!("key-changed"))?;
    let key = &mut config.pages[place.page].keys[place.key];
    if Some(&*key) != before {
        return Err(fl!("key-changed"));
    }
    change(key);
    Ok(place)
}

/// Puts a copy of the key behind it.
pub fn duplicate_key(config: &mut Config, place: Place) -> Result<Place, String> {
    let copy = key(config, place).ok_or_else(|| fl!("key-gone"))?.clone();
    let next = place.key + 1;
    room_on(config, place.page)?.keys.insert(next, copy);
    Ok(Place { key: next, ..place })
}

/// Returns the key and the number of the one to select next, if there is one.
pub fn delete_key(config: &mut Config, place: Place) -> Result<(Key, Option<usize>), String> {
    key(config, place).ok_or_else(|| fl!("key-gone"))?;
    let keys = &mut config.pages[place.page].keys;
    let deleted = keys.remove(place.key);
    let next = keys.len().checked_sub(1).map(|last| place.key.min(last));
    Ok((deleted, next))
}

/// Moves a key so that it has the number `to.key` afterwards, or the last one if
/// there are fewer.
pub fn move_key(config: &mut Config, from: Place, to: Place) -> Result<Place, String> {
    key(config, from).ok_or_else(|| fl!("key-gone"))?;
    if from.page != to.page {
        room_on(config, to.page)?;
    }
    let moved = config.pages[from.page].keys.remove(from.key);
    let keys = &mut config.pages[to.page].keys;
    let key = to.key.min(keys.len());
    keys.insert(key, moved);
    Ok(Place { key, ..to })
}

/// Gives the key another action. Its label and icon belong to what it has done
/// before, so they change as well, unless only its command has been edited.
pub fn change_action(key: &mut Key, choice: Choice) {
    let had_command = matches!(key.action, Action::Launch { .. } | Action::Run { .. });
    if !(choice.is_typed && had_command) {
        key.label = choice.label;
        key.icon = choice.icon;
    }
    key.action = choice.action;
}

pub fn add_page(config: &mut Config) -> usize {
    let is_free = |name: &String| config.pages.iter().all(|page| page.name != *name);
    let numbered = (2_usize..).map(|number| fl!("page-new-number", number = number));
    let mut names = iter::once(fl!("page-new")).chain(numbered);
    let name = names.find(is_free).expect("endless");
    config.pages.push(Page {
        name,
        keys: Vec::new(),
    });
    config.pages.len() - 1
}

/// Returns the page and the number of the one to show next.
pub fn delete_page(config: &mut Config, page: usize) -> Result<(Page, usize), String> {
    if page >= config.pages.len() {
        return Err(fl!("page-gone"));
    }
    if config.pages.len() == 1 {
        return Err(fl!("page-last"));
    }
    let deleted = config.pages.remove(page);
    Ok((deleted, page.min(config.pages.len() - 1)))
}

/// Moves a page so that it has the number `to` afterwards.
pub fn move_page(config: &mut Config, from: usize, to: usize) -> Result<(), String> {
    if from.max(to) >= config.pages.len() {
        return Err(fl!("page-gone"));
    }
    let page = config.pages.remove(from);
    config.pages.insert(to, page);
    Ok(())
}

/// The name of a key or a page as it is saved.
pub fn check_name(text: &str) -> Result<String, String> {
    let name = text.trim();
    match name.chars().count() {
        0 => Err(fl!("name-missing")),
        1..=MAX_NAME => Ok(name.to_owned()),
        _ => Err(fl!("name-too-long", most = MAX_NAME)),
    }
}

/// A name for a key from somewhere else, such as a program.
pub fn short_name(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() <= MAX_NAME {
        return name.to_owned();
    }
    // One character is for the ellipsis.
    let start: String = name.chars().take(MAX_NAME).collect();
    let words = start.rsplit_once(char::is_whitespace);
    let short = match words.map(|(words, _)| words.trim_end_matches([' ', '-', '–'])) {
        Some(words) if !words.is_empty() => words.to_owned(),
        _ => start.chars().take(MAX_NAME - 1).collect(),
    };
    format!("{short}…")
}

/// The place between two neighbours where something would be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    /// The neighbour that is nearer to the pointer.
    pub neighbour: usize,
    pub is_behind: bool,
}

impl Gap {
    /// The number of things before it.
    fn position(self) -> usize {
        self.neighbour + usize::from(self.is_behind)
    }

    /// The number that something has after it has been dropped here. `from` is its
    /// number before that, if it is one of these things. `None` if it stays where
    /// it is.
    pub fn landing(self, from: Option<usize>) -> Option<usize> {
        let position = self.position();
        match from {
            // Its own place is free by then.
            Some(from) if from < position => Some(position - 1),
            _ => Some(position),
        }
        .filter(|landing| from != Some(*landing))
    }
}

/// The gap at a point in a grid with `count` keys, all measures in the same unit.
/// `None` if there are no keys.
pub fn gap_at(x: f64, y: f64, tile: f64, space: f64, count: usize) -> Option<Gap> {
    let last = count.checked_sub(1)?;
    let cell = |at: f64| (at / (tile + space)).max(0.0) as usize;
    let column = cell(x).min(COLUMNS - 1);
    let under = cell(y) * COLUMNS + column;
    if under > last {
        return Some(Gap {
            neighbour: last,
            is_behind: true,
        });
    }
    Some(Gap {
        neighbour: under,
        is_behind: x > column as f64 * (tile + space) + tile / 2.0,
    })
}

/// What to show after a change from elsewhere, such as undo: the first key that
/// is another one now, if possible on the current page. If keys are only gone,
/// the page they were on.
pub fn changed_place(old: &Config, new: &Config, page: usize) -> Option<(usize, Option<usize>)> {
    let changed_key = |page: usize| {
        let place = |key| Place { page, key };
        let is_other = |number: &usize| key(old, place(*number)) != key(new, place(*number));
        (0..new.pages[page].keys.len()).find(is_other)
    };
    let count = new.pages.len();
    let pages = [page].into_iter().filter(|page| *page < count);
    let changed: Vec<_> = pages
        .chain(0..count)
        .filter(|page| old.pages.get(*page) != Some(&new.pages[*page]))
        .map(|page| (page, changed_key(page)))
        .collect();
    let has_key = changed.iter().find(|(_, key)| key.is_some());
    if let Some(place) = has_key.or(changed.first()) {
        return Some(*place);
    }
    // Only pages at the end are gone.
    (old.pages.len() > count).then(|| (count - 1, None))
}

/// Who has changed the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// This area: what is selected is right, whatever it looks like now.
    Here,
    /// Undo or the file. The selected key may be about to get another name.
    Elsewhere { is_editing: bool },
}

/// What to select after a change, and whether that is what was selected before.
pub fn selection(old: &Config, new: &Config, place: Place, origin: Origin) -> (Place, bool) {
    let Origin::Elsewhere { is_editing } = origin else {
        return (place, true);
    };
    if is_editing && let Some(place) = follow(old, new, place) {
        return (place, true);
    }
    let Some((page, key)) = changed_place(old, new, place.page) else {
        return (place, true);
    };
    let key = key.unwrap_or(if page == place.page { place.key } else { 0 });
    (Place { page, key }, false)
}

/// Where the key at this place is after a change from elsewhere, so that whoever
/// is editing it goes on with the same one. `None` if it is gone.
pub fn follow(old: &Config, new: &Config, place: Place) -> Option<Place> {
    let page = follow_page(&old.pages, &new.pages, place.page)?;
    let keys = (&old.pages[place.page].keys, &new.pages[page].keys);
    let key = match find_again(keys.0, keys.1, place.key) {
        Found::At(key) => key,
        Found::Among(changed) => {
            let before = keys.0.get(place.key)?;
            let after = keys.1.get(place.key)?;
            let is_edited = after.action == before.action
                || (&after.label, &after.icon) == (&before.label, &before.icon);
            (is_edited && changed.contains(&place.key)).then_some(place.key)?
        }
    };
    Some(Place { page, key })
}

/// The same for a page. It is still the same one with another name or with other
/// keys.
pub fn follow_page(old: &[Page], new: &[Page], page: usize) -> Option<usize> {
    let changed = match find_again(old, new, page) {
        Found::At(page) => return Some(page),
        Found::Among(changed) => changed,
    };
    let before = old.get(page)?;
    let is_edited = |after: &Page| after.name == before.name || after.keys == before.keys;
    if changed.contains(&page) && is_edited(&new[page]) {
        return Some(page);
    }
    let only = |is_it: &dyn Fn(&Page) -> bool| {
        let mut found = changed.clone().filter(|page| is_it(&new[*page]));
        found.next().filter(|_| found.next().is_none())
    };
    only(&|after| after.name == before.name)
        .or_else(|| only(&|after| !after.keys.is_empty() && after.keys == before.keys))
}

enum Found {
    At(usize),
    /// Not as it was. If it is still there, it is one of these.
    Among(Range<usize>),
}

/// Finds a thing again after its list has changed. Another one may look the same,
/// so it counts first what is around it, and only then what it is like.
fn find_again<T: PartialEq>(old: &[T], new: &[T], index: usize) -> Found {
    let is_same = |pair: &(&T, &T)| pair.0 == pair.1;
    let start = old.iter().zip(new).take_while(is_same).count();
    if index < start {
        return Found::At(index);
    }
    let rest = old.len().min(new.len()) - start;
    let pairs = old.iter().rev().zip(new.iter().rev()).take(rest);
    let end = pairs.take_while(is_same).count();
    if index < old.len() && index >= old.len() - end {
        return Found::At(index + new.len() - old.len());
    }
    // Between what is the same at the start and at the end.
    let changed = start..new.len() - end;
    let Some(thing) = old.get(index) else {
        return Found::Among(changed);
    };
    let alike = |list: &[T], places: Range<usize>| -> Vec<usize> {
        places.filter(|place| list[*place] == *thing).collect()
    };
    let before = alike(old, start..old.len() - end);
    let after = alike(new, changed.clone());
    // If there are fewer, the ones that are left may be the others.
    let place = before.iter().position(|place| *place == index);
    match place.and_then(|place| after.get(place)) {
        Some(place) if after.len() >= before.len() => Found::At(*place),
        _ => Found::Among(changed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn new_key(label: &str) -> Key {
        Key {
            label: label.into(),
            icon: "steam".into(),
            hold: false,
            action: Action::HideDeck,
        }
    }

    /// Pages by the letters of their keys, called 0, 1 and so on.
    fn config(pages: &[&str]) -> Config {
        let page = |(number, keys): (usize, &&str)| Page {
            name: number.to_string(),
            keys: keys.chars().map(|key| new_key(&key.to_string())).collect(),
        };
        Config {
            pages: pages.iter().enumerate().map(page).collect(),
            discord_client_id: None,
            home: None,
        }
    }

    fn keys(config: &Config) -> Vec<String> {
        let keys = |page: &Page| page.keys.iter().map(|key| key.label.as_str()).collect();
        config.pages.iter().map(keys).collect()
    }

    fn names(config: &Config) -> String {
        config.pages.iter().map(|page| page.name.as_str()).collect()
    }

    fn at(page: usize, key: usize) -> Place {
        Place { page, key }
    }

    const FULL: &str = "abcdefghijklmnopqr";

    fn choice(label: &str, action: Action) -> Choice {
        Choice {
            label: label.into(),
            icon: "chromium".into(),
            action,
            is_typed: false,
        }
    }

    fn launch(words: &[&str]) -> Action {
        Action::Launch {
            command: words.iter().map(|&word| word.to_owned()).collect(),
        }
    }

    #[test]
    fn arrow_keys_stay_on_what_is_there() {
        use Direction::{Down, Left, Right, Up};
        // Two rows, the second one with three places.
        for (from, direction, to) in [
            (0, Left, 0),
            (3, Left, 2),
            (6, Left, 5),
            (5, Right, 6),
            (8, Right, 8),
            (2, Up, 2),
            (7, Up, 1),
            (1, Down, 7),
            // Nothing right below, but there is something in that row.
            (4, Down, 8),
            (7, Down, 7),
        ] {
            assert_eq!(step(9, from, direction), to, "{from} {direction:?}");
        }
        assert_eq!(step(1, 0, Down), 0);
        assert_eq!(step(0, 0, Right), 0);
    }

    #[test]
    fn a_key_moves_within_its_page() {
        for (from, to, expected, place) in [
            (0, 2, "bcad", 2),
            (3, 0, "dabc", 0),
            (1, 1, "abcd", 1),
            (1, 9, "acdb", 3),
        ] {
            let mut config = config(&["abcd", "x"]);
            let moved = move_key(&mut config, at(0, from), at(0, to));
            assert_eq!(moved, Ok(at(0, place)));
            assert_eq!(keys(&config), [expected, "x"]);
        }
    }

    #[test]
    fn a_key_moves_to_another_page() {
        let mut config = config(&["abc", "xy", ""]);
        assert_eq!(move_key(&mut config, at(0, 1), at(1, 1)), Ok(at(1, 1)));
        assert_eq!(keys(&config), ["ac", "xby", ""]);
        assert_eq!(move_key(&mut config, at(1, 0), at(2, 18)), Ok(at(2, 0)));
        assert_eq!(keys(&config), ["ac", "by", "x"]);
    }

    #[test]
    fn a_full_page_takes_nothing_more() {
        let mut config = config(&["abc", FULL]);
        let before = config.clone();
        let reason = move_key(&mut config, at(0, 0), at(1, 3)).unwrap_err();
        assert!(reason.contains("“1”") && reason.contains("18"), "{reason}");
        add_key(&mut config, 1, choice("z", Action::HideDeck)).unwrap_err();
        duplicate_key(&mut config, at(1, 3)).unwrap_err();
        assert_eq!(config, before);
        // Within it everything can still move, and away from it.
        assert_eq!(move_key(&mut config, at(1, 17), at(1, 0)), Ok(at(1, 0)));
        assert_eq!(move_key(&mut config, at(1, 0), at(0, 3)), Ok(at(0, 3)));
    }

    #[test]
    fn what_is_gone_cannot_be_changed() {
        let mut config = config(&["a"]);
        let before = config.clone();
        move_key(&mut config, at(0, 1), at(0, 0)).unwrap_err();
        move_key(&mut config, at(0, 0), at(1, 0)).unwrap_err();
        delete_key(&mut config, at(3, 0)).unwrap_err();
        duplicate_key(&mut config, at(0, 1)).unwrap_err();
        add_key(&mut config, 1, choice("z", Action::HideDeck)).unwrap_err();
        move_page(&mut config, 0, 1).unwrap_err();
        delete_page(&mut config, 1).unwrap_err();
        assert_eq!(config, before);
        assert_eq!(key(&config, at(0, 1)), None);
        assert_eq!(key(&config, at(1, 0)), None);
    }

    #[test]
    fn a_new_key_is_the_last_one_and_a_copy_comes_next() {
        let mut config = config(&["ab", ""]);
        let place = add_key(&mut config, 0, choice("c", launch(&["chromium"])));
        assert_eq!(place, Ok(at(0, 2)));
        let added = key(&config, at(0, 2)).unwrap();
        assert_eq!((added.icon.as_str(), added.hold), ("chromium", false));
        assert_eq!(duplicate_key(&mut config, at(0, 0)), Ok(at(0, 1)));
        assert_eq!(keys(&config), ["aabc", ""]);
    }

    #[test]
    fn after_deleting_the_next_key_is_selected() {
        let mut config = config(&["zabc"]);
        let mut delete = |number| {
            let (key, next) = delete_key(&mut config, at(0, number)).unwrap();
            (key.label, next)
        };
        assert_eq!(delete(0), ("z".into(), Some(0)));
        assert_eq!(delete(1), ("b".into(), Some(1)));
        assert_eq!(delete(1), ("c".into(), Some(0)));
        assert_eq!(delete(0), ("a".into(), None));
    }

    #[test]
    fn another_program_brings_its_name_and_icon() {
        let old = Key {
            label: "Mein Browser".into(),
            hold: true,
            action: launch(&["firefox"]),
            ..new_key("")
        };
        let mut key = old.clone();
        change_action(&mut key, choice("Chromium", launch(&["chromium.desktop"])));
        assert_eq!(
            (key.label.as_str(), key.icon.as_str()),
            ("Chromium", "chromium")
        );
        assert!(key.hold);

        // Even if it is started by the same one.
        let noctalia = |word: &str| Action::Run {
            command: vec!["noctalia".into(), "msg".into(), word.into()],
        };
        let mut key = Key {
            action: noctalia("lock"),
            ..old.clone()
        };
        change_action(&mut key, choice("Pipette", noctalia("color-pick")));
        assert_eq!(key.label, "Pipette");
    }

    #[test]
    fn an_edited_command_is_still_what_the_user_calls_it() {
        let old = Key {
            action: launch(&["firefox"]),
            ..new_key("Mein Browser")
        };
        let typed = |action: &Action| Choice {
            is_typed: true,
            ..choice("firefox", action.clone())
        };
        let action = launch(&["firefox", "--private-window"]);
        let mut key = old.clone();
        change_action(&mut key, typed(&action));
        let expected = Key {
            action: action.clone(),
            ..old
        };
        assert_eq!(key, expected);
        // There was no command before.
        let mut key = new_key("Deck ausblenden");
        change_action(&mut key, typed(&action));
        assert_eq!(key.label, "firefox");
    }

    #[test]
    fn pages_are_added_moved_and_deleted() {
        let mut config = config(&["a", "b", "c"]);
        move_page(&mut config, 0, 2).unwrap();
        assert_eq!(names(&config), "120");
        move_page(&mut config, 2, 1).unwrap();
        assert_eq!(names(&config), "102");
        let mut delete = |page| {
            let (page, next) = delete_page(&mut config, page).unwrap();
            (page.name, next)
        };
        assert_eq!(delete(0), ("1".into(), 0));
        assert_eq!(delete(1), ("2".into(), 0));
        assert_eq!(add_page(&mut config), 1);
        assert_eq!(add_page(&mut config), 2);
        assert_eq!(names(&config), "0New pageNew page 2");
    }

    /// Whatever language the window has the next time.
    #[test]
    fn a_new_page_is_called_so_in_the_language_of_the_window() {
        let mut config = config(&["a"]);
        for language in [Language::De, Language::De, Language::En, Language::De] {
            let _language = speak(language);
            add_page(&mut config);
        }
        let names: Vec<_> = config.pages[1..].iter().map(|page| &page.name).collect();
        let expected = ["Neue Seite", "Neue Seite 2", "New page", "Neue Seite 3"];
        assert_eq!(names, expected);
    }

    #[test]
    fn the_last_page_stays() {
        let _german = speak(Language::De);
        let mut config = config(&["a"]);
        let reason = delete_page(&mut config, 0).unwrap_err();
        assert!(reason.contains("letzte Seite"), "{reason}");
        assert_eq!(names(&config), "0");
    }

    #[test]
    fn a_name_has_1_to_40_characters() {
        assert_eq!(check_name("  Größe "), Ok("Größe".into()));
        assert_eq!(check_name(&"ü".repeat(40)), Ok("ü".repeat(40)));
        assert!(check_name(&"ü".repeat(41)).unwrap_err().contains("40"));
        for empty in ["", " \t"] {
            assert!(check_name(empty).unwrap_err().contains("enter a name"));
        }
    }

    #[test]
    fn a_long_name_of_a_program_is_cut_between_words() {
        assert_eq!(short_name(" Dead Cells "), "Dead Cells");
        let long = "METAL GEAR SOLID 2 Sons of Liberty - Master Collection Version";
        assert_eq!(short_name(long), "METAL GEAR SOLID 2 Sons of Liberty…");
        assert_eq!(short_name(&"x".repeat(50)), format!("{}…", "x".repeat(39)));
        let exact = format!("{} b", "a".repeat(38));
        assert_eq!(short_name(&exact), exact);
        for name in [long, &"ü ".repeat(40)] {
            check_name(&short_name(name)).unwrap();
        }
    }

    #[test]
    fn a_gap_is_beside_the_key_under_the_pointer() {
        // Tiles of 100 with 10 between them, two rows with 6 and 3 keys.
        let gap = |x, y| gap_at(x, y, 100.0, 10.0, 9).unwrap();
        let behind = |neighbour| Gap {
            neighbour,
            is_behind: true,
        };
        let before = |neighbour| Gap {
            neighbour,
            is_behind: false,
        };
        assert_eq!(gap(20.0, 20.0), before(0));
        assert_eq!(gap(80.0, 20.0), behind(0));
        assert_eq!(gap(130.0, 20.0), before(1));
        // At the end of a row the mark stays there.
        assert_eq!(gap(640.0, 50.0), behind(5));
        assert_eq!(gap(20.0, 130.0), before(6));
        // Beyond the last key and outside.
        assert_eq!(gap(500.0, 130.0), behind(8));
        assert_eq!(gap(20.0, 300.0), behind(8));
        assert_eq!(gap(-5.0, -5.0), before(0));
        assert_eq!(gap(9999.0, 0.0), behind(5));
        assert_eq!(gap_at(20.0, 20.0, 100.0, 10.0, 0), None);
    }

    #[test]
    fn dropping_beside_itself_changes_nothing() {
        let gap = |neighbour, is_behind| Gap {
            neighbour,
            is_behind,
        };
        assert_eq!(gap(1, true).landing(Some(2)), None);
        assert_eq!(gap(2, false).landing(Some(2)), None);
        assert_eq!(gap(2, true).landing(Some(2)), None);
        assert_eq!(gap(3, false).landing(Some(2)), None);
        assert_eq!(gap(3, true).landing(Some(2)), Some(3));
        assert_eq!(gap(1, false).landing(Some(2)), Some(1));
        // From another page.
        assert_eq!(gap(2, false).landing(None), Some(2));
        assert_eq!(gap(2, true).landing(None), Some(3));
    }

    #[test]
    fn after_undo_the_change_is_shown() {
        let old = config(&["abc", "xyz"]);
        let place = |new: &Config, page| changed_place(&old, new, page);
        assert_eq!(place(&old, 0), None);
        // On the other page, and on this one.
        assert_eq!(place(&config(&["abc", "xyyz"]), 0), Some((1, Some(2))));
        assert_eq!(place(&config(&["aXbc", "xz"]), 1), Some((1, Some(1))));
        // A key less at the end: nothing there to select.
        assert_eq!(place(&config(&["ab", "xyz"]), 1), Some((0, None)));
        // Moved away again from the end of this page.
        let moved = config(&["ac", "xyzb"]);
        assert_eq!(changed_place(&moved, &old, 1), Some((0, Some(1))));
        // A page has come back, or is gone.
        let page = |name: &str| Page {
            name: name.into(),
            keys: vec![new_key("n")],
        };
        let mut more = old.clone();
        more.pages.insert(1, page("neu"));
        assert_eq!(place(&more, 0), Some((1, Some(0))));
        let mut fewer = old.clone();
        fewer.pages.pop();
        assert_eq!(place(&fewer, 1), Some((0, None)));
    }

    #[test]
    fn an_edited_key_is_followed() {
        let old = config(&["abc"]);
        let follow = |new: &Config| follow(&old, new, at(0, 1));
        assert_eq!(follow(&config(&["aXb"])), Some(at(0, 2)));
        assert_eq!(follow(&config(&["Xbc"])), Some(at(0, 1)));
        // Renamed, such as by undo while typing its name.
        let mut renamed = old.clone();
        renamed.pages[0].keys[1].label = "neu".into();
        assert_eq!(follow(&renamed), Some(at(0, 1)));
        // Another one in its place, or none.
        let mut replaced = renamed;
        replaced.pages[0].keys[1].action = launch(&["steam"]);
        assert_eq!(follow(&replaced), None);
        assert_eq!(follow(&config(&["a"])), None);
        assert_eq!(super::follow(&old, &old, at(0, 3)), None);
    }

    /// Two keys that are the same, as after duplicating one.
    #[test]
    fn an_edited_key_is_not_taken_for_its_twin() {
        let renamed = |keys: &str, number: usize| {
            let mut config = config(&[keys]);
            config.pages[0].keys[number].label.push('!');
            config
        };
        for (old, key, new, expected) in [
            // Only this one was edited.
            ("bb", 1, renamed("bb", 1), Some(1)),
            ("bb", 0, renamed("bb", 0), Some(0)),
            ("abcb", 3, renamed("abcb", 3), Some(3)),
            // The twin was.
            ("bb", 1, renamed("bb", 0), Some(1)),
            // This one and others, so the twin that is left is not it.
            ("cbb", 2, renamed("dbb", 2), Some(2)),
            // Both have moved.
            ("bbc", 1, config(&["xbbc"]), Some(2)),
            ("bbc", 1, config(&["cbb"]), Some(2)),
            // Nobody can say which one is gone.
            ("bbc", 1, config(&["bc"]), None),
        ] {
            let followed = follow(&config(&[old]), &new, at(0, key));
            let expected = expected.map(|key| at(0, key));
            assert_eq!(followed, expected, "{old} {key} {:?}", keys(&new));
        }
    }

    #[test]
    fn an_edited_key_is_followed_with_its_page() {
        // The new page begins with the same key.
        let old = config(&["ab", "c"]);
        let mut new = old.clone();
        let page = Page {
            name: "neu".into(),
            ..config(&["ax"]).pages.remove(0)
        };
        new.pages.insert(0, page);
        assert_eq!(follow(&old, &new, at(0, 0)), Some(at(1, 0)));
        assert_eq!(follow(&old, &new, at(1, 0)), Some(at(2, 0)));
        // Its page is gone, and there is another one in its place.
        new.pages.remove(1);
        assert_eq!(follow(&old, &new, at(0, 0)), None);
    }

    #[test]
    fn a_page_is_followed() {
        let page = |name: &str, keys: &str| Page {
            name: name.into(),
            ..config(&[keys]).pages.remove(0)
        };
        let old = [page("Apps", "ab"), page("System", "c"), page("Leer", "")];
        let follow = |new: &[Page], number| follow_page(&old, new, number);
        assert_eq!(follow(&old, 1), Some(1));
        let [apps, system, empty] = old.clone();
        let new = page("Neu", "");
        let more = [new.clone(), apps.clone(), system.clone(), empty.clone()];
        assert_eq!((0..3).map(|n| follow(&more, n)).max(), Some(Some(3)));
        assert_eq!(follow(&more, 0), Some(1));
        let sorted = [empty.clone(), system.clone(), apps.clone()];
        assert_eq!(follow(&sorted, 0), Some(2));
        // Another name or other keys, but not both.
        let renamed = [apps.clone(), system.clone(), page("Voll", "")];
        assert_eq!(follow(&renamed, 2), Some(2));
        let edited = [page("Apps", "abx"), system.clone(), empty.clone()];
        assert_eq!(follow(&edited, 0), Some(0));
        let moved = [
            new.clone(),
            page("Apps", "abx"),
            system.clone(),
            empty.clone(),
        ];
        assert_eq!(follow(&moved, 0), Some(1));
        let replaced = [new, system.clone(), empty.clone()];
        assert_eq!(follow(&replaced, 0), None);
        assert_eq!(follow(&[system, empty], 0), None);
        assert_eq!(follow(&old, 3), None);
        // The same name twice says nothing.
        let twice = [page("X", ""), page("Apps", "x"), page("Apps", "y")];
        assert_eq!(follow(&twice, 0), None);
    }

    /// As it is when somebody renames a copy: every letter is a change.
    #[test]
    fn typing_stays_with_the_selected_key() {
        for origin in [Origin::Here, Origin::Elsewhere { is_editing: true }] {
            let mut config = config(&["bb"]);
            let mut place = at(0, 1);
            for letter in " privat".chars() {
                let old = config.clone();
                config.pages[place.page].keys[place.key].label.push(letter);
                let is_same;
                (place, is_same) = selection(&old, &config, place, origin);
                assert!(is_same);
            }
            assert_eq!(keys(&config), ["bb privat"], "{origin:?}");
            assert_eq!(place, at(0, 1));
        }
    }

    #[test]
    fn a_change_from_elsewhere_is_selected() {
        let old = config(&["abc", "xyz"]);
        let select = |new: &Config, place, is_editing| {
            selection(&old, new, place, Origin::Elsewhere { is_editing })
        };
        assert_eq!(select(&old, at(0, 2), false), (at(0, 2), true));
        let new = config(&["Xabc", "xyz"]);
        assert_eq!(select(&new, at(0, 1), false), (at(0, 0), false));
        // Not while somebody is typing, unless the key is gone.
        assert_eq!(select(&new, at(0, 1), true), (at(0, 2), true));
        assert_eq!(
            select(&config(&["ac", "xyz"]), at(0, 1), true),
            (at(0, 1), false)
        );
        // Keys are only gone: the same number here, the first one elsewhere.
        let new = config(&["ab", "xyz"]);
        assert_eq!(select(&new, at(0, 1), false), (at(0, 1), false));
        assert_eq!(select(&new, at(1, 1), false), (at(0, 0), false));
        // What this area has done itself is no reason to go anywhere.
        assert_eq!(
            selection(&old, &new, at(1, 1), Origin::Here),
            (at(1, 1), true)
        );
    }

    /// While a dialog is open, the file may change.
    #[test]
    fn a_dialog_is_for_the_page_and_the_key_it_was_opened_on() {
        let seen = config(&["ab", "c"]);
        let new_page = |keys: &str| Page {
            name: "neu".into(),
            ..config(&[keys]).pages.remove(0)
        };
        let add = |config: &mut Config, page| {
            add_key_since(config, &seen, page, choice("z", Action::HideDeck))
        };
        let rename = |config: &mut Config, place| {
            change_key_since(config, &seen, place, |key| key.label.push('!'))
        };
        // Another page before it, which even begins with the same key.
        let mut more = seen.clone();
        more.pages.insert(0, new_page("a"));
        assert_eq!(add(&mut more, 0), Ok(at(1, 2)));
        assert_eq!(rename(&mut more, at(0, 0)), Ok(at(1, 0)));
        assert_eq!(keys(&more), ["a", "a!bz", "c"]);
        // Nothing has happened, or something that does not matter.
        let mut same = seen.clone();
        same.pages[1].keys.push(new_key("x"));
        assert_eq!(rename(&mut same, at(0, 1)), Ok(at(0, 1)));
        assert_eq!(add(&mut same, 1), Ok(at(1, 2)));
        assert_eq!(keys(&same), ["ab!", "cxz"]);
        // The page is another one now.
        let mut other = seen.clone();
        other.pages[0] = new_page("a");
        let before = other.clone();
        assert!(add(&mut other, 0).unwrap_err().contains("page"));
        assert!(rename(&mut other, at(0, 0)).unwrap_err().contains("key"));
        // The same key, but no longer the one that was shown.
        let mut edited = seen.clone();
        edited.pages[0].keys[0].hold = true;
        rename(&mut edited, at(0, 0)).unwrap_err();
        assert_eq!(other, before);
    }
}
