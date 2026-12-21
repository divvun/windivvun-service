//! Finding the misspelt words of a text.

use std::sync::Arc;

use divvun_fst::tokenizer::Tokenize;

use crate::library::Language;
use crate::wordlists::{Listed, Wordlists};

/// A misspelt word: where it is in the text, in UTF-16 code units as Windows
/// counts them, and what to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    pub start: u32,
    pub length: u32,
    pub correction: Correction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Correction {
    /// Offer the speller's suggestions.
    Suggest,
    /// Put this in its place.
    Replace(String),
}

/// The misspelt words of a text, each found as it is asked for.
pub struct Misspellings {
    language: Arc<Language>,
    lists: Arc<Wordlists>,
    text: String,
    /// How far the text has been checked, in bytes and in code units.
    at: usize,
    at_utf16: usize,
}

impl Misspellings {
    pub fn new(language: Arc<Language>, lists: Arc<Wordlists>, text: String) -> Misspellings {
        Misspellings {
            language,
            lists,
            text,
            at: 0,
            at_utf16: 0,
        }
    }

    fn correction(&self, word: &str) -> Option<Correction> {
        match self.lists.listed(word) {
            Some(Listed::Correct) => return None,
            Some(Listed::Replaced(replacement)) => return Some(Correction::Replace(replacement)),
            Some(Listed::Wrong) => return Some(Correction::Suggest),
            None => {}
        }
        let speller = self.language.speller()?;
        if speller.is_correct(word) {
            return None;
        }
        speller.prepare(word);
        Some(Correction::Suggest)
    }
}

impl Iterator for Misspellings {
    type Item = Misspelling;

    fn next(&mut self) -> Option<Misspelling> {
        loop {
            let rest = &self.text[self.at..];
            let (skipped, word) = rest.word_indices().next()?;
            let start = self.at_utf16 + utf16_len(&rest[..skipped]);
            let length = utf16_len(word);
            let correction = self.correction(word);
            self.at += skipped + word.len();
            self.at_utf16 = start + length;
            if let Some(correction) = correction {
                return Some(Misspelling {
                    start: u32::try_from(start).ok()?,
                    length: u32::try_from(length).ok()?,
                    correction,
                });
            }
        }
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The answer to a request for suggestions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suggestions {
    /// The word is correct.
    Correct,
    /// These, best first, which may be none.
    These(Vec<String>),
}

pub fn suggest(language: &Language, lists: &Wordlists, word: &str) -> Suggestions {
    let excluded = match lists.listed(word) {
        Some(Listed::Correct) => return Suggestions::Correct,
        Some(Listed::Replaced(replacement)) => return Suggestions::These(vec![replacement]),
        Some(Listed::Wrong) => true,
        None => false,
    };
    match language.speller() {
        Some(speller) if excluded || !speller.is_correct(word) => {
            Suggestions::These(speller.suggest(word))
        }
        None if excluded => Suggestions::These(Vec::new()),
        _ => Suggestions::Correct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speller::Speller;
    use crate::speller::tests::Words;

    fn language(words: &[&'static str]) -> Arc<Language> {
        let engine = Words {
            words: words.to_vec(),
            ..Words::default()
        };
        Arc::new(Language::fixed("se-NO", Speller::new(Box::new(engine))))
    }

    /// The misspelt words of `text`, cut out of it by the positions given.
    fn misspelt(text: &str, words: &[&'static str], lists: Wordlists) -> Vec<(String, Correction)> {
        let units: Vec<u16> = text.encode_utf16().collect();
        Misspellings::new(language(words), Arc::new(lists), text.to_string())
            .map(|m| {
                let range = m.start as usize..(m.start + m.length) as usize;
                let word = String::from_utf16(&units[range]).unwrap();
                (word, m.correction)
            })
            .collect()
    }

    #[test]
    fn only_words_the_speller_does_not_know_are_misspelt() {
        assert_eq!(
            misspelt(
                "Mun lean, dutnje. Mun leam!",
                &["Mun", "lean"],
                Wordlists::default()
            ),
            [
                ("dutnje".to_string(), Correction::Suggest),
                ("leam".to_string(), Correction::Suggest),
            ]
        );
        assert_eq!(misspelt("", &[], Wordlists::default()), []);
        assert_eq!(misspelt(" ... \n", &[], Wordlists::default()), []);
    }

    /// Windows counts in UTF-16 code units, of which an emoji has two.
    #[test]
    fn positions_count_utf16_code_units() {
        assert_eq!(
            misspelt("😀 čáppa 𐐷 beanna", &["čáppa"], Wordlists::default()),
            [
                ("𐐷".to_string(), Correction::Suggest),
                ("beanna".to_string(), Correction::Suggest),
            ]
        );
    }

    #[test]
    fn the_users_lists_come_before_the_speller() {
        let lists = Wordlists::default();
        lists.set_ignored(vec!["beanna".into()]);
        lists.set_excluded(vec!["beana".into()]);
        lists.set_replaced(vec!["bussa\tbussá".into()]);
        assert_eq!(
            misspelt("beanna beana bussa", &["beana"], lists),
            [
                ("beana".to_string(), Correction::Suggest),
                ("bussa".to_string(), Correction::Replace("bussá".into())),
            ]
        );
    }

    #[test]
    fn suggestions_are_for_misspelt_words_only() {
        let language = language(&["beana", "bussá"]);
        let lists = Wordlists::default();
        lists.set_added(vec!["Divvun".into()]);
        lists.set_excluded(vec!["bussá".into()]);
        lists.set_replaced(vec!["bussa\tbussá".into()]);
        let suggest = |word| suggest(&language, &lists, word);
        let these = |words: &[&str]| {
            Suggestions::These(words.iter().map(|word| word.to_string()).collect())
        };
        assert_eq!(suggest("beana"), Suggestions::Correct);
        assert_eq!(suggest("Divvun"), Suggestions::Correct);
        assert_eq!(suggest("beanna"), these(&["beana", "bussá"]));
        assert_eq!(suggest("bussá"), these(&["beana"]));
        assert_eq!(suggest("bussa"), these(&["bussá"]));
    }
}
