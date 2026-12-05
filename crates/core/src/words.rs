//! The nearest spelling of a word, for an error that names the fix.

/// The word of `known` nearest to `word` in edit distance, the first on a tie.
pub(crate) fn nearest<'known>(word: &str, known: &[&'known str]) -> Option<&'known str> {
    known
        .iter()
        .min_by_key(|candidate| edit_distance(word, candidate))
        .copied()
}

/// The Levenshtein distance between `left` and `right`, in characters.
pub(crate) fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, left_character) in left.chars().enumerate() {
        let mut row_now = vec![row + 1];
        for (column, right_character) in right.iter().enumerate() {
            let substitution = previous[column] + usize::from(left_character != *right_character);
            let deletion = previous[column + 1] + 1;
            let insertion = row_now[column] + 1;
            row_now.push(substitution.min(deletion).min(insertion));
        }
        previous = row_now;
    }
    previous[right.len()]
}

/// The words of `known` within two edits of `word`, nearest first.
pub(crate) fn close<'known>(word: &str, known: &[&'known str]) -> Vec<&'known str> {
    let mut close: Vec<(usize, &str)> = known
        .iter()
        .map(|candidate| (edit_distance(word, candidate), *candidate))
        .filter(|(distance, _)| *distance <= 2)
        .collect();
    close.sort_unstable();
    close.into_iter().map(|(_, candidate)| candidate).collect()
}

/// The words of `known` within two edits of `word` that are nearest to it.
/// Several tie when they are as near as each other.
pub(crate) fn nearest_close<'known>(word: &str, known: &[&'known str]) -> Vec<&'known str> {
    let close: Vec<(usize, &str)> = known
        .iter()
        .map(|candidate| (edit_distance(word, candidate), *candidate))
        .filter(|(distance, _)| *distance <= 2)
        .collect();
    let Some(nearest) = close.iter().map(|(distance, _)| *distance).min() else {
        return Vec::new();
    };
    close
        .into_iter()
        .filter(|(distance, _)| *distance == nearest)
        .map(|(_, candidate)| candidate)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_counts_insertions_deletions_and_substitutions() {
        assert_eq!(edit_distance("name", "name"), 0);
        assert_eq!(edit_distance("nmae", "name"), 2);
        assert_eq!(edit_distance("names", "name"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn the_nearest_word_is_the_closest_spelling() {
        let known = ["name", "urepo", "environments", "check"];
        assert_eq!(nearest("environment", &known), Some("environments"));
        assert_eq!(nearest("chek", &known), Some("check"));
        assert_eq!(nearest("anything", &[]), None);
    }

    #[test]
    fn close_words_are_within_two_edits() {
        assert_eq!(close("web", &["webs", "api", "wb", "site"]), ["wb", "webs"]);
    }
}
