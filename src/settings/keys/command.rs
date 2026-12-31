//! A command as one line of text. Words and quotes are those of the shell, but
//! nothing else is: `$HOME`, `|` and `>` are text.

use std::borrow::Cow;
use std::fmt;
use std::str::Chars;

use crate::fl;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    /// The quote that is never closed.
    OpenQuote(char),
    /// A backslash with nothing after it.
    OpenEscape,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            Self::OpenQuote(quote) => fl!("command-open-quote", quote = quote.to_string()),
            Self::OpenEscape => fl!("command-open-escape"),
        })
    }
}

impl std::error::Error for CommandError {}

/// The words of a command line. Quotes hold a word together, a backslash takes
/// the next character as it is.
pub fn split(line: &str) -> Result<Vec<String>, CommandError> {
    let mut words = Vec::new();
    // `None` between two words; an empty one can only come from quotes.
    let mut word: Option<String> = None;
    let mut rest = line.chars();
    while let Some(character) = rest.next() {
        match character {
            ' ' | '\t' | '\n' | '\r' => words.extend(word.take()),
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                read_quoted(&mut rest, character, word)?;
            }
            '\\' => {
                let next = rest.next().ok_or(CommandError::OpenEscape)?;
                word.get_or_insert_default().push(next);
            }
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Ok(words)
}

/// Adds everything up to the closing quote to the word.
fn read_quoted(rest: &mut Chars, quote: char, word: &mut String) -> Result<(), CommandError> {
    let open = CommandError::OpenQuote(quote);
    loop {
        let character = rest.next().ok_or(open)?;
        if character == quote {
            return Ok(());
        }
        if character != '\\' || quote == '\'' {
            word.push(character);
            continue;
        }
        let next = rest.next().ok_or(open)?;
        if !is_special(next) {
            word.push('\\');
        }
        word.push(next);
    }
}

/// What a backslash is for between double quotes.
fn is_special(character: char) -> bool {
    matches!(character, '"' | '\\' | '$' | '`')
}

/// The line that [`split`] takes apart into these words. It means the same in a
/// shell.
pub fn join(words: &[String]) -> String {
    let words: Vec<_> = words.iter().map(|word| quote(word)).collect();
    words.join(" ")
}

fn quote(word: &str) -> Cow<'_, str> {
    let is_plain =
        |character: char| character.is_alphanumeric() || "-_./:=,@%+".contains(character);
    if !word.is_empty() && word.chars().all(is_plain) {
        return word.into();
    }
    if !word.contains('\'') {
        return format!("'{word}'").into();
    }
    let mut quoted = String::from("\"");
    for character in word.chars() {
        if is_special(character) {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, speak};

    fn words(line: &str) -> Vec<String> {
        split(line).unwrap()
    }

    #[test]
    fn words_are_separated_by_any_number_of_spaces() {
        assert_eq!(
            words("noctalia msg  session\tlock "),
            ["noctalia", "msg", "session", "lock"]
        );
        assert!(words("").is_empty());
        assert!(words("  \n ").is_empty());
        assert_eq!(words("größe Straße"), ["größe", "Straße"]);
        // As in the shell, this one is not a space.
        assert_eq!(words("a\u{a0}b"), ["a\u{a0}b"]);
    }

    #[test]
    fn quotes_hold_a_word_together() {
        assert_eq!(words("a 'b c' \"d  e\""), ["a", "b c", "d  e"]);
        assert_eq!(words("--titel='Guten Tag'\"!\""), ["--titel=Guten Tag!"]);
        assert_eq!(words("a '' \"\""), ["a", "", ""]);
        assert_eq!(words("'it is \"so\"' \"it's\""), ["it is \"so\"", "it's"]);
    }

    #[test]
    fn a_backslash_takes_the_next_character_as_it_is() {
        assert_eq!(words(r#"a\ b \"c \\ \'"#), ["a b", "\"c", "\\", "'"]);
        // Between double quotes only where it is needed, between single quotes never.
        assert_eq!(words(r#""\"\\\$\`\n""#), [r#""\$`\n"#]);
        assert_eq!(words(r"'\n\'"), [r"\n\"]);
    }

    #[test]
    fn nothing_of_the_shell_works() {
        let line = "echo $HOME ${X} $(id) `id` | cat > /tmp/x && a; b * ~ # c";
        let expected: Vec<_> = line.split(' ').collect();
        assert_eq!(words(line), expected);
    }

    #[test]
    fn open_quotes_are_an_error() {
        assert_eq!(split("a 'b c"), Err(CommandError::OpenQuote('\'')));
        assert_eq!(split("a \"b 'c'"), Err(CommandError::OpenQuote('"')));
        assert_eq!(split("a \"b\\"), Err(CommandError::OpenQuote('"')));
        assert_eq!(split("a\\"), Err(CommandError::OpenEscape));
        let reasons = || {
            [CommandError::OpenQuote('\''), CommandError::OpenEscape].map(|error| error.to_string())
        };
        let en = [
            "The closing quotation mark ' is missing.",
            "A character is missing after the last \\.",
        ];
        assert_eq!(reasons(), en);
        let _german = speak(Language::De);
        let de = [
            "Das Anführungszeichen ' wird nicht geschlossen.",
            "Nach dem letzten \\ fehlt ein Zeichen.",
        ];
        assert_eq!(reasons(), de);
    }

    #[test]
    fn a_joined_command_is_easy_to_read() {
        let join = |words: &[&str]| {
            join(
                &words
                    .iter()
                    .map(|&word| word.to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(join(&["hyprpicker", "-a", "-n"]), "hyprpicker -a -n");
        assert_eq!(
            join(&["env", "A=1", "x:y/z@1,5%+ü"]),
            "env A=1 x:y/z@1,5%+ü"
        );
        assert_eq!(join(&["sh", "-c", "a | b $HOME"]), "sh -c 'a | b $HOME'");
        assert_eq!(join(&["echo", "it's", ""]), "echo \"it's\" ''");
        assert_eq!(join(&[]), "");
    }

    /// Numbers that only look random. The same seed gives the same ones.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            // splitmix64
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) % sides as u64) as usize
        }
    }

    /// With LEDGEDECK_SEED the run with that seed is repeated.
    #[test]
    fn splitting_a_joined_command_gives_the_same_words() {
        let given = std::env::var("LEDGEDECK_SEED").ok();
        let seed = given.map_or_else(|| getrandom::u64().unwrap(), |seed| seed.parse().unwrap());
        println!("LEDGEDECK_SEED={seed}");
        let mut dice = Dice(seed);
        let characters: Vec<char> = "ab1äß€🎮 \t\n'\"\\$`|><&;*~#=%-()\u{a0}\u{301}\u{7f}\0"
            .chars()
            .collect();
        for _ in 0..1000 {
            let words: Vec<String> = (0..dice.roll(6))
                .map(|_| {
                    let length = dice.roll(8);
                    (0..length)
                        .map(|_| characters[dice.roll(characters.len())])
                        .collect()
                })
                .collect();
            let line = join(&words);
            assert_eq!(
                split(&line).as_ref(),
                Ok(&words),
                "LEDGEDECK_SEED={seed}: {line}"
            );
        }
    }
}
