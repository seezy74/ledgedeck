//! The texts of the logins are wrapped and numbered for the terminal. This takes
//! them apart, so that the window shows the same words in its own way.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(String),
    /// With its number.
    Step(u32, String),
    Point(String),
}

pub fn blocks(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut is_open = false;
    for line in text.lines() {
        let words = line.trim();
        if words.is_empty() {
            is_open = false;
            continue;
        }
        let is_indented = line.starts_with(' ');
        if is_indented && let Some(block) = item(words) {
            blocks.push(block);
            is_open = true;
            continue;
        }
        match blocks.last_mut() {
            // Only its own lines are indented.
            Some(Block::Step(_, text) | Block::Point(text)) if is_open && is_indented => {
                append(text, words);
            }
            Some(Block::Paragraph(text)) if is_open => append(text, words),
            _ => blocks.push(Block::Paragraph(words.to_owned())),
        }
        is_open = true;
    }
    blocks
}

fn append(text: &mut String, words: &str) {
    text.push(' ');
    text.push_str(words);
}

fn item(words: &str) -> Option<Block> {
    if let Some(point) = words.strip_prefix("- ") {
        return Some(Block::Point(point.to_owned()));
    }
    let (number, step) = words.split_once(". ")?;
    Some(Block::Step(number.parse().ok()?, step.to_owned()))
}

/// The first sentence without its full stop, and the rest.
pub fn headline(text: &str) -> (String, String) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (title, rest) = text.split_once(". ").unwrap_or((&text, ""));
    let title = title.strip_suffix('.').unwrap_or(title);
    (title.to_owned(), rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_paragraphs_steps_and_points() {
        let text = "\
Titel

Ein Satz, der
umbrochen ist.
  1. Zuerst das
     hier: http://a
  12. Dann das.
Danach ohne Leerzeile.

  - Ein Punkt,
    der länger ist.
  - Noch einer.
";
        let expected = [
            Block::Paragraph("Titel".into()),
            Block::Paragraph("Ein Satz, der umbrochen ist.".into()),
            Block::Step(1, "Zuerst das hier: http://a".into()),
            Block::Step(12, "Dann das.".into()),
            Block::Paragraph("Danach ohne Leerzeile.".into()),
            Block::Point("Ein Punkt, der länger ist.".into()),
            Block::Point("Noch einer.".into()),
        ];
        assert_eq!(blocks(text), expected);
        assert_eq!(blocks("\n\n"), []);
    }

    #[test]
    fn the_first_sentence_is_the_headline() {
        let split = |text| {
            let (title, rest) = headline(text);
            format!("{title}|{rest}")
        };
        assert_eq!(
            split("\nFertig. Das geht\njetzt. Gut."),
            "Fertig|Das geht jetzt. Gut."
        );
        assert_eq!(split("Wird geprüft …"), "Wird geprüft …|");
        assert_eq!(split("Fertig."), "Fertig|");
        // No sentence ends in a number.
        assert_eq!(split("Version 1.2 ist da. Ja."), "Version 1.2 ist da|Ja.");
    }
}
