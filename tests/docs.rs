//! What people read before they have the program.

use std::fs;
use std::path::Path;

use ledgedeck::config::{Config, parse};

/// Side by side in English and in German.
const PAIRS: [[&str; 2]; 2] = [
    ["README.md", "README.de.md"],
    ["docs/known-issues.md", "docs/bekannte-fehler.md"],
];

fn read(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

/// Where the links and pictures lead.
fn links(text: &str) -> Vec<&str> {
    let ends = text.split("](").skip(1);
    ends.map(|rest| rest.split(')').next().unwrap()).collect()
}

/// Headings, lists, tables and code, without their words.
fn structure(text: &str) -> Vec<String> {
    let mut is_code = false;
    let mut parts = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with("```") {
            is_code = !is_code;
            parts.push(line.to_owned());
        } else if !is_code {
            let sign = line.split(' ').next().unwrap();
            let is_part = sign.starts_with(['#', '|', '-', '!']) || sign.ends_with('.');
            let is_step = sign.trim_end_matches('.').parse::<u8>().is_ok();
            if is_part && (is_step || !sign.ends_with('.')) {
                let picture = sign.starts_with('!').then_some("!");
                parts.push(picture.unwrap_or(sign).to_owned());
            }
        }
    }
    parts
}

#[test]
fn both_languages_have_the_same_structure() {
    for [en, de] in PAIRS {
        assert_eq!(structure(&read(en)), structure(&read(de)), "{en}");
    }
}

#[test]
fn both_languages_link_to_each_other_right_below_the_title() {
    for [en, de] in PAIRS {
        for (page, other) in [(en, de), (de, en)] {
            let text = read(page);
            let first = text.lines().nth(2).unwrap();
            let name = other.rsplit('/').next().unwrap();
            assert_eq!(links(first), [name], "{page}");
        }
    }
}

#[test]
fn no_link_leads_nowhere() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut local = 0;
    for page in PAIRS.concat().into_iter().chain(["i18n/README.md"]) {
        let text = read(page);
        for link in links(&text) {
            if link.starts_with("https://") {
                continue;
            }
            let directory = root.join(page).parent().unwrap().to_owned();
            assert!(directory.join(link).is_file(), "{page}: {link}");
            local += 1;
        }
    }
    assert!(local > 10, "{local}");
}

/// The pictures show the language of the text around them, and the same scenes.
#[test]
fn every_language_has_its_own_pictures() {
    let pictures = |page: &str, language: &str| -> Vec<String> {
        let directory = format!("docs/images/{language}/");
        let text = read(page);
        let shown = links(&text)
            .into_iter()
            .filter(|link| link.ends_with(".png"));
        let mut names: Vec<_> = shown
            .map(|link| link.strip_prefix(&directory).expect(link).to_owned())
            .collect();
        names.sort();
        let files = Path::new(env!("CARGO_MANIFEST_DIR")).join(&directory);
        let mut files: Vec<_> = fs::read_dir(files)
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(names, files, "all of them are shown");
        names
    };
    let [en, de] = PAIRS[0];
    assert_eq!(pictures(en, "en"), pictures(de, "de"));
}

#[test]
fn the_example_of_a_configuration_is_valid() {
    let example = |page: &str| -> Config {
        let text = read(page);
        let (_, rest) = text.split_once("```toml\n").unwrap();
        parse(rest.split_once("```").unwrap().0).unwrap()
    };
    for (page, name) in PAIRS[0].into_iter().zip(["Bathroom", "Bad"]) {
        let config = example(page);
        assert_eq!(config.pages[0].keys[0].label, "Steam");
        let home = config.home.unwrap();
        assert_eq!(home.entities.len(), 3);
        // The name is that of a device in the example.
        assert_eq!(home.names[&home.entities[2]], name);
    }
}

/// What the project says about itself, and what it must not claim.
#[test]
fn name_license_and_origin_are_the_same_everywhere() {
    const EN: &str = "A touch deck for the Corsair Xeneon Edge on Linux: Discord mic, media, apps and Home Assistant.";
    const NOT_CORSAIR: &str = "Not affiliated with or endorsed by Corsair.";
    const DE: &str = "Ein Touch-Deck für den Corsair Xeneon Edge unter Linux: \
        Discord-Mikro, Medien, Programme und Home Assistant.";
    const NOT_CORSAIR_DE: &str = "Kein Produkt von Corsair und nicht mit Corsair verbunden.";
    const ADDRESS: &str = "https://github.com/seezy74/ledgedeck";
    // The lines of a paragraph belong together.
    let flowing = |name: &str| read(name).split_whitespace().collect::<Vec<_>>().join(" ");
    let [en, de] = PAIRS[0].map(flowing);
    for (page, texts) in [
        (&en, [EN, NOT_CORSAIR, "[MIT license](LICENSE)"]),
        (&de, [DE, NOT_CORSAIR_DE, "[MIT-Lizenz](LICENSE)"]),
    ] {
        for text in texts {
            assert!(page.contains(text), "{text}");
        }
        assert!(page.contains(&format!("git clone {ADDRESS}.git")));
    }
    let manifest = read("Cargo.toml");
    for line in [
        "license = \"MIT\"".to_owned(),
        "authors = [\"seezy74\"]".to_owned(),
        format!("repository = \"{ADDRESS}\""),
        format!("description = \"{EN} {NOT_CORSAIR}\""),
    ] {
        assert!(manifest.lines().any(|other| other == line), "{line}");
    }
    let license = read("LICENSE");
    assert!(license.starts_with("MIT License\n\nCopyright (c) 2026 seezy74\n\n"));
    assert!(license.contains("THE SOFTWARE IS PROVIDED \"AS IS\""));
}
