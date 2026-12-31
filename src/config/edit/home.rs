//! `[discord]` and `[home]`.

use toml_edit::{Array, InlineTable, Item, TomlError};

use super::entry::{above, get_mut, names_in, raw, remove, replace, set, text};
use super::layout::{Kept, Kind, Layout, Unit, comments};
use super::list::{List, Loose, Slot};
use super::pair::{pair, settle};
use crate::config::Home;

/// The lists that `[home]` may have instead of `entities`, in the order in which
/// they are read.
const SEPARATE_LISTS: [&str; 3] = ["climate", "lights", "sensors"];

pub fn edit_discord(layout: &mut Layout, client_id: Option<&str>) -> Result<(), TomlError> {
    let Some(client_id) = client_id else {
        layout.remove(Kind::Discord);
        return remove_from_root(layout, "discord");
    };
    let enter = |root: &mut Item, _: &mut Kept| {
        if let Some(discord) = get_mut(root, "discord") {
            set(discord, "client_id", text(client_id));
        }
    };
    if let Some(unit) = layout.find(Kind::Discord) {
        return unit.edit(enter);
    }
    if let Some(root) = layout.root_with("discord") {
        return root.edit(enter);
    }
    let mut unit = Unit::new(Kind::Discord, "[discord]\n".into());
    unit.edit(enter)?;
    layout.units.push(unit);
    Ok(())
}

fn remove_from_root(layout: &mut Layout, section: &str) -> Result<(), TomlError> {
    match layout.root_with(section) {
        Some(root) => root.edit(|root, kept| remove(root, section, kept)),
        None => Ok(()),
    }
}

pub fn edit_home(
    layout: &mut Layout,
    before: Option<&Home>,
    after: Option<&Home>,
) -> Result<(), TomlError> {
    let Some(after) = after else {
        layout.remove(Kind::Home);
        layout.remove(Kind::Names);
        return remove_from_root(layout, "home");
    };
    let nothing = Home::default();
    let before = before.unwrap_or(&nothing);

    let is_in_root = layout.root_with("home").is_some();
    if !is_in_root && layout.find(Kind::Home).is_none() {
        let is_names = |unit: &Unit| unit.kind == Kind::Names;
        let place = layout.units.iter().position(is_names);
        let unit = Unit::new(Kind::Home, "[home]\n".into());
        let place = place.unwrap_or(layout.units.len());
        layout.units.insert(place, unit);
    }
    let has_section_for_names = layout.find(Kind::Names).is_some();
    let place = if is_in_root { Kind::Root } else { Kind::Home };
    let mut are_names_entered = false;
    if let Some(unit) = layout.find(place) {
        unit.edit(|root, kept| {
            let Some(home) = get_mut(root, "home") else {
                return;
            };
            if before.url != after.url {
                match &after.url {
                    Some(url) => set(home, "url", text(url)),
                    None => remove(home, "url", kept),
                }
            }
            if before.entities != after.entities {
                edit_entities(home, &before.entities, &after.entities);
            }
            let is_inline = home.is_inline_table();
            if !has_section_for_names && is_inline && home.get("names").is_none() {
                if after.names.is_empty() {
                    return;
                }
                set(home, "names", InlineTable::new().into());
            }
            if let Some(names) = get_mut(home, "names") {
                edit_names(names, before, after, kept);
                are_names_entered = true;
            }
        })?;
    }
    if are_names_entered {
        return Ok(());
    }
    let enter = |root: &mut Item, kept: &mut Kept| {
        if let Some(names) = get_mut(root, "home").and_then(|home| get_mut(home, "names")) {
            edit_names(names, before, after, kept);
        }
    };
    if let Some(unit) = layout.find(Kind::Names) {
        return unit.edit(enter);
    }
    if !after.names.is_empty() {
        let mut unit = Unit::new(Kind::Names, "[home.names]\n".into());
        unit.edit(enter)?;
        let home = layout.units.iter().position(|unit| unit.kind == Kind::Home);
        let place = home.map_or(layout.units.len(), |home| home + 1);
        layout.units.insert(place, unit);
    }
    Ok(())
}

/// The file may have names that are not in `before`: reading ignores those that
/// are not valid as long as their device has not been chosen.
fn edit_names(names: &mut Item, before: &Home, after: &Home, kept: &mut Kept) {
    let mut entered = names_in(names);
    for id in &entered {
        match after.names.get(id) {
            Some(name) if before.names.get(id) == Some(name) => {}
            Some(name) => set(names, id, text(name)),
            None if after.entities.contains(id) || before.names.contains_key(id) => {
                remove(names, id, kept);
            }
            None => {}
        }
    }
    let mut others: Vec<&String> = after.names.keys().collect();
    others.sort();
    for id in after.entities.iter().chain(others) {
        if let Some(name) = after.names.get(id)
            && !entered.contains(id)
        {
            set(names, id, text(name));
            entered.push(id.clone());
        }
    }
}

fn edit_entities(home: &mut Item, before: &[String], after: &[String]) {
    let same = |new: usize, old: usize| after[new] == before[old];
    let found = pair(after.len(), before.len(), &[&same]);
    let slots = || {
        let slots = found.iter().zip(after);
        slots.map(|(old, id)| old.map_or_else(|| Slot::New(text(id).into()), Slot::Old))
    };
    let names: Vec<String> = names_in(home)
        .into_iter()
        .filter(|name| SEPARATE_LISTS.contains(&name.as_str()))
        .collect();
    if let Some(entities) = get_mut(home, "entities").and_then(Item::as_array_mut) {
        List::read(entities).write(slots().collect(), entities);
    } else if let Some((first, others)) = names.split_first() {
        let lists = SeparateLists::read(home, first, before);
        let entities = lists.merge(slots().collect(), &found);
        replace(home, first, "entities", entities.into());
        for name in others {
            remove(home, name, &mut Kept::new());
        }
    } else {
        let mut entities = Array::new();
        List::read(&entities).write(slots().collect(), &mut entities);
        set(home, "entities", entities.into());
    }
}

/// The three lists as one, with their comments.
struct SeparateLists {
    entries: Vec<Loose>,
    /// Comments that belong to a list and not to an entry, for each of them
    /// above the entry with which it began.
    notes: Vec<String>,
    /// Comments below the last entry.
    end: String,
}

impl SeparateLists {
    /// What stands above and behind the `first` list in the file stays there.
    fn read(home: &Item, first: &str, before: &[String]) -> Self {
        let mut lists = Self {
            entries: Vec::new(),
            notes: Vec::new(),
            end: String::new(),
        };
        let mut note = String::new();
        for name in SEPARATE_LISTS {
            let Some(array) = home.get(name).and_then(Item::as_array) else {
                continue;
            };
            if name != first {
                note += &comments(above(home, name));
                note += &comments(raw(array.decor().suffix()));
            }
            let (opening, entries, end) = List::read(array).loosen();
            note += &opening;
            for entry in entries {
                let id = entry.value.as_str();
                // One that has been there before is not shown again.
                if id == before.get(lists.entries.len()).map(String::as_str) {
                    lists.entries.push(entry);
                    lists.notes.push(std::mem::take(&mut note));
                } else {
                    note += &comments(&entry.above);
                    note += &comments(&entry.behind);
                }
            }
            note += &end;
        }
        lists.end = note;
        lists
    }

    fn merge(self, slots: Vec<Slot>, found: &[Option<usize>]) -> Array {
        let (notes, end) = settle(self.notes, found);
        let slots = slots.into_iter().zip(notes).map(|(slot, note)| {
            let mut entry = match slot {
                Slot::Old(old) => self.entries[old].clone(),
                Slot::Changed(_, value) => value.into(),
                Slot::New(new) => new,
            };
            entry.above.insert_str(0, &note);
            Slot::New(entry)
        });
        let mut array = Array::new();
        List::read(&array).write(slots.collect(), &mut array);
        let end = end + &self.end;
        if !end.is_empty() {
            let lines: String = end.lines().map(|line| format!("  {line}\n")).collect();
            let trailing = raw(Some(array.trailing())).to_owned();
            let line = trailing.strip_suffix('\n').unwrap_or(&trailing);
            array.set_trailing(format!("{line}\n{lines}"));
        }
        array
    }
}
