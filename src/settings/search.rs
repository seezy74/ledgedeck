//! Finding something by typing part of it, whatever its case and accents.

use gtk::glib;

/// The text without case and accents: "Müßig" and "mussig" are the same.
pub fn fold(text: &str) -> String {
    let text = glib::normalize(glib::casefold(text), glib::NormalizeMode::All);
    let is_accent = |character: &char| matches!(character, '\u{300}'..='\u{36f}');
    text.chars()
        .filter(|character| !is_accent(character))
        .collect()
}

/// How well something fits a query, the best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    Start,
    StartOfWord,
    Inside,
    /// Only with what is known about it besides its name.
    Other,
}

/// `None` if it does not fit. All three have to be [folded](fold). Every word of
/// the query has to be somewhere.
pub fn fit(query: &str, name: &str, other: &str) -> Option<Fit> {
    let query = query.trim();
    if name.starts_with(query) {
        return Some(Fit::Start);
    }
    let starts_word = |(at, _): (usize, &str)| {
        let before = name[..at].chars().next_back();
        before.is_none_or(|character| !character.is_alphanumeric())
    };
    if name.match_indices(query).any(starts_word) {
        return Some(Fit::StartOfWord);
    }
    let mut words = query.split_whitespace();
    if words.clone().all(|word| name.contains(word)) {
        return Some(Fit::Inside);
    }
    let fits = words.all(|word| name.contains(word) || other.contains(word));
    fits.then_some(Fit::Other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_and_accents_do_not_count() {
        assert_eq!(fold("Müßige ÉTUDE"), "mussige etude");
        // The same letter in two parts.
        assert_eq!(fold("Mu\u{308}ll"), fold("müll"));
    }

    #[test]
    fn what_starts_with_the_query_fits_best() {
        let fit = |query: &str, name: &str| fit(&fold(query), &fold(name), "browser internet web");
        assert_eq!(fit("chr", "Chromium"), Some(Fit::Start));
        assert_eq!(fit("web", "Brave Web Browser"), Some(Fit::StartOfWord));
        assert_eq!(fit("ß", "Größe"), Some(Fit::Inside));
        assert_eq!(fit("browser brave", "Brave Web Browser"), Some(Fit::Inside));
        assert_eq!(fit("internet", "Chromium"), Some(Fit::Other));
        assert_eq!(fit("chromium web", "Chromium"), Some(Fit::Other));
        assert_eq!(fit("mail", "Chromium"), None);
        assert_eq!(fit("chromium mail", "Chromium"), None);
        // Nothing typed yet.
        assert_eq!(fit(" ", "Chromium"), Some(Fit::Start));
        let order = [Fit::Start, Fit::StartOfWord, Fit::Inside, Fit::Other];
        assert!(order.is_sorted());
    }
}
