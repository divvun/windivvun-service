//! The user's own words, which Windows keeps and gives each provider.

use std::collections::{HashMap, HashSet};

use parking_lot::RwLock;

#[derive(Debug, Default)]
pub struct Wordlists(RwLock<Lists>);

#[derive(Debug, Default)]
struct Lists {
    ignored: HashSet<String>,
    added: HashSet<String>,
    excluded: HashSet<String>,
    replaced: HashMap<String, String>,
}

/// What the user's lists say of a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    /// It is correct, whatever the speller says.
    Correct,
    /// It is wrong, whatever the speller says.
    Wrong,
    /// It is always to be replaced by this.
    Replaced(String),
}

impl Wordlists {
    pub fn set_ignored(&self, words: Vec<String>) {
        self.0.write().ignored = words.into_iter().collect();
    }

    pub fn set_added(&self, words: Vec<String>) {
        self.0.write().added = words.into_iter().collect();
    }

    pub fn set_excluded(&self, words: Vec<String>) {
        self.0.write().excluded = words.into_iter().collect();
    }

    /// `pairs` are each a word and its replacement, with a tab or a `|`
    /// between them. Anything else is left out.
    pub fn set_replaced(&self, pairs: Vec<String>) {
        self.0.write().replaced = pairs
            .iter()
            .filter_map(|pair| pair.split_once(['\t', '|']))
            .map(|(word, replacement)| (word.to_string(), replacement.to_string()))
            .collect();
    }

    /// What the lists say of `word`, if they say anything.
    pub fn listed(&self, word: &str) -> Option<Listed> {
        let lists = self.0.read();
        if lists.ignored.contains(word) || lists.added.contains(word) {
            Some(Listed::Correct)
        } else if let Some(replacement) = lists.replaced.get(word) {
            Some(Listed::Replaced(replacement.clone()))
        } else if lists.excluded.contains(word) {
            Some(Listed::Wrong)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn a_word_added_or_ignored_is_correct_even_if_it_is_on_another_list() {
        let lists = Wordlists::default();
        lists.set_ignored(words(&["a", "both"]));
        lists.set_added(words(&["b"]));
        lists.set_excluded(words(&["a", "b", "c"]));
        lists.set_replaced(words(&["both\tneither"]));
        assert_eq!(lists.listed("a"), Some(Listed::Correct));
        assert_eq!(lists.listed("b"), Some(Listed::Correct));
        assert_eq!(lists.listed("both"), Some(Listed::Correct));
        assert_eq!(lists.listed("c"), Some(Listed::Wrong));
        assert_eq!(lists.listed("d"), None);
    }

    #[test]
    fn replacements_are_pairs_with_a_tab_or_a_bar_between_them() {
        let lists = Wordlists::default();
        lists.set_replaced(words(&["dat\tdet", "ko|go", "alone"]));
        assert_eq!(lists.listed("dat"), Some(Listed::Replaced("det".into())));
        assert_eq!(lists.listed("ko"), Some(Listed::Replaced("go".into())));
        assert_eq!(lists.listed("alone"), None);
    }

    #[test]
    fn a_new_list_replaces_the_one_before_it() {
        let lists = Wordlists::default();
        lists.set_added(words(&["a"]));
        lists.set_added(words(&["b"]));
        assert_eq!(lists.listed("a"), None);
        assert_eq!(lists.listed("b"), Some(Listed::Correct));
    }
}
