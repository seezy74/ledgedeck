//! Two people have changed the same configuration: whose change counts where.

use super::edit::Plan;
use super::{Config, Home, Key, Page, validate};

use crate::fl;

/// A page or a key. Those of `base` keep their identity, wherever they are now.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Id<T> {
    Old(T),
    Mine(T),
    Theirs(T),
}

type Place = (usize, usize);

/// Applies what has changed from `base` to `mine` to `theirs`. Where both have
/// changed the same field, mine counts. The error says why it is not possible.
/// So is a key that one side has turned into another one if the other side has
/// changed it as well: half of each would be neither.
///
/// Nothing of either side disappears unnoticed: what one has changed and the
/// other deleted is an error.
pub fn merge(base: &Config, mine: &Config, theirs: &Config) -> Result<Config, String> {
    let merged = Config {
        pages: if base.pages == mine.pages {
            theirs.pages.clone()
        } else {
            Pages::new(base, mine, theirs).merge()?
        },
        discord_client_id: pick(
            &base.discord_client_id,
            &mine.discord_client_id,
            &theirs.discord_client_id,
        ),
        home: merge_home(&base.home, &mine.home, &theirs.home)?,
    };
    validate(&merged).map_err(|error| error.reason)?;
    Ok(merged)
}

fn pick<T: PartialEq + Clone>(base: &T, mine: &T, theirs: &T) -> T {
    if mine == base { theirs } else { mine }.clone()
}

/// Which elements the new list has, and in which order. Mine counts if I have
/// changed it. What the other list has added comes behind its predecessor.
fn arrange<T: PartialEq + Clone>(base: &[T], mine: &[T], theirs: &[T]) -> Vec<T> {
    let kept = |list: &[T]| -> Vec<T> {
        let everywhere = |id: &&T| base.contains(id) && mine.contains(id) && theirs.contains(id);
        list.iter().filter(everywhere).cloned().collect()
    };
    let (frame, other) = if kept(mine) == kept(base) {
        (theirs, mine)
    } else {
        (mine, theirs)
    };
    let stays = |id: &&T| other.contains(id) || !base.contains(id);
    let mut list: Vec<T> = frame.iter().filter(stays).cloned().collect();
    for (index, id) in other.iter().enumerate() {
        if base.contains(id) || list.contains(id) {
            continue;
        }
        let mut before = other[..index].iter().rev();
        let place = before.find_map(|before| list.iter().position(|id| id == before));
        list.insert(place.map_or(0, |place| place + 1), id.clone());
    }
    list
}

/// What has happened to something that the other side does not have any more.
#[derive(Debug, Clone, Copy)]
enum Loss {
    /// It is one of mine.
    Gone,
    /// It is one of theirs.
    Deleted,
}

fn merge_home(
    base: &Option<Home>,
    mine: &Option<Home>,
    theirs: &Option<Home>,
) -> Result<Option<Home>, String> {
    if mine == base {
        return Ok(theirs.clone());
    }
    let [base, mine, theirs] = [base, mine, theirs].map(|home| home.clone().unwrap_or_default());
    for (side, other, what) in [
        (&mine, &theirs, Loss::Gone),
        (&theirs, &mine, Loss::Deleted),
    ] {
        let lost = side.entities.iter().find(|id| {
            let is_deleted = base.entities.contains(id) && !other.entities.contains(id);
            is_deleted && side.names.get(*id) != base.names.get(*id)
        });
        if let Some(id) = lost {
            let name = side.names.get(id).unwrap_or(id);
            return Err(match what {
                Loss::Gone => fl!("merge-device-gone", name = name),
                Loss::Deleted => fl!("merge-device-deleted", name = name),
            });
        }
    }
    let entities = arrange(&base.entities, &mine.entities, &theirs.entities);
    // Also those that wait for their device.
    let named = [&mine, &theirs]
        .into_iter()
        .flat_map(|home| home.names.keys());
    let name = |id: &String| {
        let [base, mine, theirs] = [&base, &mine, &theirs].map(|home| home.names.get(id));
        Some((id.clone(), pick(&base, &mine, &theirs)?.clone()))
    };
    Ok(Some(Home {
        url: pick(&base.url, &mine.url, &theirs.url),
        names: named.filter_map(name).collect(),
        entities,
    }))
}

/// The pages of one side.
struct Side<'a> {
    pages: &'a [Page],
    page_ids: Vec<Id<usize>>,
    /// Those of every page.
    key_ids: Vec<Vec<Id<Place>>>,
}

impl<'a> Side<'a> {
    fn new(
        base: &[Page],
        pages: &'a [Page],
        new_page: fn(usize) -> Id<usize>,
        new_key: fn(Place) -> Id<Place>,
    ) -> Self {
        let plan = Plan::new(base, pages);
        let page_ids = plan.pages.iter().enumerate();
        let key_ids = plan.keys.iter().enumerate().map(|(page, keys)| {
            let ids = keys.iter().enumerate();
            ids.map(|(key, old)| old.map_or(new_key((page, key)), Id::Old))
                .collect()
        });
        Self {
            pages,
            page_ids: page_ids
                .map(|(page, old)| old.map_or(new_page(page), Id::Old))
                .collect(),
            key_ids: key_ids.collect(),
        }
    }

    fn page(&self, id: Id<usize>) -> Option<usize> {
        self.page_ids.iter().position(|&other| other == id)
    }

    fn keys(&self, page: Id<usize>) -> &[Id<Place>] {
        self.page(page).map_or(&[], |page| &self.key_ids[page])
    }

    fn all_keys(&self) -> impl Iterator<Item = (Id<Place>, Id<usize>, &'a Key)> {
        let pages = self.page_ids.iter().zip(&self.key_ids).zip(self.pages);
        pages.flat_map(|((&page, ids), content)| {
            let keys = ids.iter().zip(&content.keys);
            keys.map(move |(&id, key)| (id, page, key))
        })
    }

    /// The page a key is on, and the key.
    fn key(&self, id: Id<Place>) -> Option<(Id<usize>, &'a Key)> {
        let mut keys = self.all_keys();
        keys.find_map(|(other, page, key)| (other == id).then_some((page, key)))
    }
}

struct Pages<'a> {
    base: Side<'a>,
    mine: Side<'a>,
    theirs: Side<'a>,
}

impl<'a> Pages<'a> {
    fn new(base: &'a Config, mine: &'a Config, theirs: &'a Config) -> Self {
        let base = base.pages.as_slice();
        Self {
            base: Side::new(base, base, Id::Old, Id::Old),
            mine: Side::new(base, &mine.pages, Id::Mine, Id::Mine),
            theirs: Side::new(base, &theirs.pages, Id::Theirs, Id::Theirs),
        }
    }

    fn merge(&self) -> Result<Vec<Page>, String> {
        let (base, mine, theirs) = (&self.base, &self.mine, &self.theirs);
        for (id, _, old) in base.all_keys() {
            if let (Some((_, mine)), Some((_, theirs))) = (mine.key(id), theirs.key(id))
                && (is_another(old, mine) || is_another(old, theirs))
                && mine != old
                && theirs != old
                && mine != theirs
            {
                return Err(fl!("merge-key-changed-twice", name = &mine.label));
            }
        }
        let mut merged = Vec::new();
        let mut used = Vec::new();
        for id in arrange(&base.page_ids, &mine.page_ids, &theirs.page_ids) {
            let ids = arrange(base.keys(id), mine.keys(id), theirs.keys(id));
            let mut keys = Vec::new();
            for key in ids {
                if let Some((page, content)) = self.key(key)
                    && page == id
                {
                    keys.push(content);
                    used.push(key);
                }
            }
            let name = |side: &Side| side.page(id).map(|page| side.pages[page].name.clone());
            let name = match (name(base), name(mine), name(theirs)) {
                (Some(base), Some(mine), Some(theirs)) => pick(&base, &mine, &theirs),
                (_, mine, theirs) => mine.or(theirs).unwrap_or_default(),
            };
            merged.push(Page { name, keys });
        }

        for (side, other, what) in [(mine, theirs, Loss::Gone), (theirs, mine, Loss::Deleted)] {
            for (page, content) in side.page_ids.iter().zip(side.pages) {
                let old = base.page(*page).map(|page| &base.pages[page].name);
                if other.page(*page).is_none() && old.is_some_and(|old| *old != content.name) {
                    return Err(match what {
                        Loss::Gone => fl!("merge-page-gone", name = &content.name),
                        Loss::Deleted => fl!("merge-page-deleted", name = &content.name),
                    });
                }
            }
        }
        for (side, what) in [(mine, Loss::Gone), (theirs, Loss::Deleted)] {
            let is_changed = |id, page, key| base.key(id) != Some((page, key));
            let lost = side
                .all_keys()
                .find(|&(id, page, key)| !used.contains(&id) && is_changed(id, page, key));
            if let Some((_, _, key)) = lost {
                return Err(match what {
                    Loss::Gone => fl!("merge-key-gone", name = &key.label),
                    Loss::Deleted => fl!("merge-key-deleted", name = &key.label),
                });
            }
        }
        Ok(merged)
    }

    /// Where a key belongs and what it is, unless one side has deleted it.
    fn key(&self, id: Id<Place>) -> Option<(Id<usize>, Key)> {
        let Id::Old(_) = id else {
            let (page, key) = self.mine.key(id).or_else(|| self.theirs.key(id))?;
            return Some((page, key.clone()));
        };
        let (base_page, base) = self.base.key(id)?;
        let (mine_page, mine) = self.mine.key(id)?;
        let (theirs_page, theirs) = self.theirs.key(id)?;
        let key = Key {
            label: pick(&base.label, &mine.label, &theirs.label),
            icon: pick(&base.icon, &mine.icon, &theirs.icon),
            hold: pick(&base.hold, &mine.hold, &theirs.hold),
            action: pick(&base.action, &mine.action, &theirs.action),
        };
        Some((pick(&base_page, &mine_page, &theirs_page), key))
    }
}

/// Not a changed key, but a different one in the same place.
fn is_another(old: &Key, new: &Key) -> bool {
    let changed = [
        old.label != new.label,
        old.icon != new.icon,
        old.action != new.action,
    ];
    changed.into_iter().filter(|&changed| changed).count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Action, default_text, parse};
    use crate::i18n::{Language, speak};

    const DEFAULT: &str = default_text(Language::En);

    fn key(label: &str) -> Key {
        Key {
            label: label.into(),
            icon: label.into(),
            hold: false,
            action: Action::Workspace { name: label.into() },
        }
    }

    /// Pages such as `"A:abc B:d"` with a key for every letter.
    fn config(pages: &str) -> Config {
        let page = |page: &str| {
            let (name, keys) = page.split_once(':').unwrap();
            Page {
                name: name.into(),
                keys: keys.chars().map(|label| key(&label.to_string())).collect(),
            }
        };
        Config {
            pages: pages.split(' ').map(page).collect(),
            discord_client_id: None,
            home: None,
        }
    }

    fn text(config: &Config) -> String {
        let page = |page: &Page| {
            let keys: String = page.keys.iter().map(|key| key.label.as_str()).collect();
            format!("{}:{keys}", page.name)
        };
        config.pages.iter().map(page).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn keys_and_pages_of_both_sides_come_together() {
        for (base, mine, theirs, expected) in [
            // Added, on both sides, in several places.
            ("A:abc", "A:abcx", "A:yabc", "A:yabcx"),
            ("A:abc", "A:axbc", "A:abyc", "A:axbyc"),
            ("A:", "A:x", "A:", "A:x"),
            // Deleted.
            ("A:abc", "A:ac", "A:abcy", "A:acy"),
            ("A:abcd", "A:acd", "A:abc", "A:ac"),
            // My order, their keys; their order, my keys.
            ("A:abc", "A:cab", "A:abyc", "A:caby"),
            ("A:abc", "A:abcx", "A:cba", "A:cxba"),
            // To another page.
            ("A:abc B:d", "A:ac B:db", "A:abcy B:d", "A:acy B:db"),
            ("A:abc B:d", "A:ac B:db", "A:bca B:d", "A:ca B:db"),
            ("A:ab B: C:", "A:b B:a C:", "A:b B: C:a", "A:b B:a C:"),
            // Pages.
            ("A:a B:b", "A:a B:b X:", "A:a Y:y B:b", "A:a Y:y B:b X:"),
            ("A:a B:b", "B:b A:a", "A:ay B:b", "B:b A:ay"),
            ("A:a B:b", "X:a B:b", "A:ay B:b", "X:ay B:b"),
            ("A:a B:b C:c", "A:a C:c", "A:a B:b C:cy", "A:a C:cy"),
        ] {
            let merged = merge(&config(base), &config(mine), &config(theirs));
            let merged = merged.unwrap_or_else(|error| panic!("{base} {mine} {theirs}: {error}"));
            assert_eq!(text(&merged), expected, "{base} | {mine} | {theirs}");
        }
    }

    #[test]
    fn fields_of_the_same_key_come_together_and_mine_counts() {
        let base = config("A:abc");
        let mut mine = base.clone();
        mine.pages[0].keys[1].label = "Meine".into();
        mine.pages[0].keys[1].hold = true;
        // The key has moved, and its symbol is another one.
        let mut theirs = config("A:cab");
        theirs.pages[0].keys[2].icon = "neu".into();
        let merged = merge(&base, &mine, &theirs).unwrap();
        let expected = Key {
            label: "Meine".into(),
            icon: "neu".into(),
            hold: true,
            ..key("b")
        };
        assert_eq!(merged.pages[0].keys, [key("c"), key("a"), expected]);

        theirs.pages[0].keys[2] = Key {
            label: "Ihre".into(),
            ..key("b")
        };
        let merged = merge(&base, &mine, &theirs).unwrap();
        assert_eq!(merged.pages[0].keys[2].label, "Meine");
    }

    #[test]
    fn what_the_other_side_has_deleted_is_not_lost_silently() {
        let _german = speak(Language::De);
        let base = config("A:abc B:d");
        let mut mine = base.clone();
        mine.pages[0].keys[1].label = "neu".into();
        let error = merge(&base, &mine, &config("A:ac B:d")).unwrap_err();
        assert_eq!(error, "Die Taste „neu“ gibt es in der Datei nicht mehr.");
        // The other way round.
        let error = merge(&base, &config("A:ac B:d"), &mine).unwrap_err();
        assert!(
            error.contains("„neu“ wurde in der Datei geändert"),
            "{error}"
        );
        // A key on a page that is gone.
        let error = merge(&base, &config("A:abc B:dx"), &config("A:abc")).unwrap_err();
        assert!(error.contains("„x“ gibt es"), "{error}");
        let error = merge(&base, &config("A:abc"), &config("A:abc B:dy")).unwrap_err();
        assert!(error.contains("„y“ wurde"), "{error}");
        let error = merge(&base, &config("A:abc X:d"), &config("A:abc")).unwrap_err();
        assert!(error.contains("Die Seite „X“ gibt es"), "{error}");
        let error = merge(&base, &config("A:abc"), &config("A:abc X:d")).unwrap_err();
        assert!(error.contains("Die Seite „X“ wurde"), "{error}");
    }

    #[test]
    fn a_renamed_device_that_the_other_side_has_deleted_is_an_error() {
        let _german = speak(Language::De);
        let config = |devices: &str, names: &str| {
            parse(&format!(
                "[home]\nentities = [{devices}]\nnames = {{ {names} }}\n[[page]]\nname = \"A\"\n"
            ))
            .unwrap()
        };
        let both = "\"light.a\", \"light.b\"";
        for (old, new, shown) in [
            ("", "\"light.b\" = \"Neu\"", "Neu"),
            ("\"light.b\" = \"Alt\"", "\"light.b\" = \"Neu\"", "Neu"),
            // Back to the name from Home Assistant.
            ("\"light.b\" = \"Alt\"", "", "light.b"),
        ] {
            let base = config(both, old);
            let named = config(both, new);
            let without = config("\"light.a\"", "");
            let error = merge(&base, &named, &without).unwrap_err();
            let expected = format!("Das Gerät „{shown}“ gibt es in der Datei nicht mehr.");
            assert_eq!(error, expected);
            let error = merge(&base, &without, &named).unwrap_err();
            assert!(
                error.contains(&format!("„{shown}“ wurde in der Datei geändert")),
                "{error}"
            );
            // Without a change to it there is nothing to lose.
            let merged = merge(&base, &without, &base).unwrap();
            assert_eq!(merged.home.unwrap().entities, ["light.a"]);
        }
        // A new one is not deleted.
        let base = config("\"light.a\"", "");
        let added = config(both, "\"light.b\" = \"Neu\"");
        let mut other = base.clone();
        other.home.as_mut().unwrap().url = Some("http://a".into());
        for (mine, theirs) in [(&added, &other), (&other, &added)] {
            let home = merge(&base, mine, theirs).unwrap().home.unwrap();
            assert_eq!(home.names["light.b"], "Neu");
        }
    }

    #[test]
    fn a_key_that_has_become_another_one_is_not_mixed() {
        let _german = speak(Language::De);
        let base = config("A:abc");
        let with = |change: fn(&mut Key)| {
            let mut config = base.clone();
            change(&mut config.pages[0].keys[1]);
            config
        };
        let replaced = [
            with(|old| *old = key("x")),
            with(|old| (old.icon, old.action) = (key("x").icon, key("x").action)),
            with(|old| (old.label, old.icon) = ("x".into(), "x".into())),
        ];
        let changed = [
            with(|old| old.label = "Meine".into()),
            with(|old| old.hold = true),
            with(|old| old.icon = "neu".into()),
            with(|old| *old = key("y")),
        ];
        for replaced in &replaced {
            for changed in &changed {
                for (mine, theirs) in [(replaced, changed), (changed, replaced)] {
                    let error = merge(&base, mine, theirs).unwrap_err();
                    assert!(error.contains("hier und in der Datei geändert"), "{error}");
                }
            }
            // The same on both sides, or nothing on one of them.
            assert_eq!(merge(&base, replaced, replaced).unwrap(), *replaced);
            let moved = config("A:bac");
            for (mine, theirs) in [(replaced, &moved), (&moved, replaced)] {
                let merged = merge(&base, mine, theirs).unwrap();
                assert_eq!(merged.pages[0].keys[0], replaced.pages[0].keys[1]);
            }
        }
    }

    #[test]
    fn the_result_follows_the_rules_of_the_file() {
        let _german = speak(Language::De);
        let base = config("A:abcdefghijklmnopq");
        let mine = config("A:abcdefghijklmnopqX");
        let error = merge(&base, &mine, &config("A:abcdefghijklmnopqY")).unwrap_err();
        assert!(error.contains("höchstens 18"), "{error}");
        let (first, second) = (config("A:a"), config("B:b"));
        assert!(merge(&config("A:a B:b"), &first, &second).is_err());
    }

    #[test]
    fn devices_and_logins_come_together() {
        let config = |text: &str| parse(&format!("{text}\n[[page]]\nname = \"A\"\n")).unwrap();
        let base = config(
            "[home]\nurl = \"http://a\"\nentities = [\"light.a\", \"light.b\", \"light.c\"]\n\
             names = { \"light.a\" = \"A\", \"light.b\" = \"B\" }",
        );
        let mine = config(
            "[home]\nurl = \"http://a\"\nentities = [\"light.c\", \"light.a\", \"light.x\"]\n\
             names = { \"light.a\" = \"Meine\" }",
        );
        let theirs = config(
            "[discord]\nclient_id = \"1\"\n[home]\nurl = \"http://b\"\n\
             entities = [\"light.a\", \"light.y\", \"light.b\", \"light.c\", \"light.x\"]\n\
             names = { \"light.a\" = \"Ihre\", \"light.c\" = \"C\", \"light.b\" = \"B\", \
             \"light.w\" = \"Wartet\" }",
        );
        let merged = merge(&base, &mine, &theirs).unwrap();
        assert_eq!(merged.discord_client_id.as_deref(), Some("1"));
        let home = merged.home.unwrap();
        assert_eq!(home.url.as_deref(), Some("http://b"));
        assert_eq!(home.entities, ["light.c", "light.a", "light.y", "light.x"]);
        let names = [
            ("light.a", "Meine"),
            ("light.c", "C"),
            ("light.w", "Wartet"),
        ];
        assert_eq!(
            home.names,
            names.map(|(id, name)| (id.into(), name.into())).into()
        );

        let none = config("");
        let merged = merge(&none, &none, &base).unwrap();
        assert_eq!(merged, base);
        let merged = merge(&none, &base, &none).unwrap();
        assert_eq!(merged, base);
    }

    #[test]
    fn a_change_of_one_side_alone_stays_as_it_is() {
        let base = parse(DEFAULT).unwrap();
        let mut changed = base.clone();
        changed.pages[0].keys.swap(0, 3);
        changed.pages[1].keys.remove(2);
        let moved = changed.pages[1].keys.remove(0);
        changed.pages[0].keys.insert(1, moved);
        changed.pages.swap(0, 1);
        assert_eq!(merge(&base, &changed, &base).unwrap(), changed);
        assert_eq!(merge(&base, &base, &changed).unwrap(), changed);
        assert_eq!(merge(&base, &changed, &changed).unwrap(), changed);
    }
}
