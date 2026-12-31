//! Which old entry a new one continues. Every step goes through the new ones in
//! their order and takes the first old one that fits and is still free, so the
//! result depends on nothing but the two lists.

/// Whether the new entry (first) may continue the old one (second).
pub type Fits<'a> = &'a dyn Fn(usize, usize) -> bool;

pub fn pair(news: usize, olds: usize, steps: &[Fits]) -> Vec<Option<usize>> {
    let mut found = vec![None; news];
    for fits in steps {
        for new in 0..news {
            if found[new].is_none() {
                found[new] = (0..olds).find(|&old| !found.contains(&Some(old)) && fits(new, old));
            }
        }
    }
    found
}

/// What is left over is taken for changed if it stands in the same place: right
/// behind the continuation of the one before it.
pub fn pair_by_place(found: &mut [Option<usize>], olds: usize) {
    for new in 0..found.len() {
        let place = match new.checked_sub(1) {
            None => Some(0),
            Some(before) => found[before].map(|old| old + 1),
        };
        if let Some(place) = place
            && found[new].is_none()
            && place < olds
            && !found.contains(&Some(place))
        {
            found[new] = Some(place);
        }
    }
}

/// Finds a new place for what stands in front of the old entries but does not
/// belong to them. It stays where it is: in front of the next old entry that has
/// not moved, or behind them all. The second part of the result is for the end.
pub fn settle(texts: Vec<String>, found: &[Option<usize>]) -> (Vec<String>, String) {
    let unmoved = unmoved(found);
    let mut settled = vec![String::new(); found.len()];
    let mut end = String::new();
    for (old, text) in texts.into_iter().enumerate() {
        let next = unmoved.iter().find(|&&new| found[new] >= Some(old));
        next.map_or(&mut end, |&new| &mut settled[new])
            .push_str(&text);
    }
    (settled, end)
}

/// The most new entries that continue old ones in the old order. Of several
/// possibilities the one that begins first.
fn unmoved(found: &[Option<usize>]) -> Vec<usize> {
    let follows = |old: Option<usize>, new: usize| found[new].is_some() && found[new] > old;
    let mut lengths = vec![0; found.len()];
    for new in (0..found.len()).rev() {
        if let old @ Some(_) = found[new] {
            let rest = (new + 1..found.len()).filter(|&next| follows(old, next));
            lengths[new] = 1 + rest.map(|next| lengths[next]).max().unwrap_or(0);
        }
    }
    let mut unmoved: Vec<usize> = Vec::new();
    loop {
        let (begin, last) = match unmoved.last() {
            None => (0, None),
            Some(&last) => (last + 1, found[last]),
        };
        let mut next = None;
        for new in (begin..found.len()).filter(|&new| follows(last, new)) {
            if next.is_none_or(|next: usize| lengths[new] > lengths[next]) {
                next = Some(new);
            }
        }
        match next {
            Some(new) => unmoved.push(new),
            None => return unmoved,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_counts_only_for_what_is_left_over() {
        let (olds, news) = (["a", "b", "c", "a"], ["c", "x", "a", "a", "y"]);
        let equal = |new: usize, old: usize| news[new] == olds[old];
        let mut found = pair(news.len(), olds.len(), &[&equal]);
        assert_eq!(found, [Some(2), None, Some(0), Some(3), None]);
        pair_by_place(&mut found, olds.len());
        // "x" stands where the second "a" was, but that one is taken.
        assert_eq!(found, [Some(2), None, Some(0), Some(3), None]);

        let mut found = [None, Some(1), None, None];
        pair_by_place(&mut found, 3);
        assert_eq!(found, [Some(0), Some(1), Some(2), None]);
    }

    #[test]
    fn what_belongs_to_nobody_stays_in_its_place() {
        let texts = || ["a", "b", "c"].map(str::to_owned).to_vec();
        for (found, expected, end) in [
            (vec![Some(0), Some(1), Some(2)], vec!["a", "b", "c"], ""),
            (vec![Some(0), Some(2)], vec!["a", "bc"], ""),
            (vec![Some(1), Some(2), Some(0)], vec!["ab", "c", ""], ""),
            (vec![Some(2), Some(0), Some(1)], vec!["", "a", "b"], "c"),
            // Two that have changed places: the text stays above both.
            (vec![Some(1), Some(0)], vec!["ab", ""], "c"),
            (vec![None, Some(1), None], vec!["", "ab", ""], "c"),
            (vec![], vec![], "abc"),
        ] {
            let (settled, rest) = settle(texts(), &found);
            assert_eq!(
                (settled, rest.as_str()),
                (words(&expected), end),
                "{found:?}"
            );
        }
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }
}
