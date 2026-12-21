//! A loaded speller, which remembers what it found.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use tracing::{debug, error};

use crate::engine::Engine;

/// How many words a speller remembers before it starts over.
const REMEMBERED: usize = 20_000;

/// How many suggestions are given, as many as 1.5.0 gave. A language's own
/// settings may have a hundred found, and some programs list all they get.
const OFFERED: usize = 10;

/// How many misspelt words may wait for their suggestions. Those of any more
/// are found when they are asked for, so that a page in another language does
/// not keep a processor busy for minutes.
const WAITING: usize = 32;

pub struct Speller {
    engine: Box<dyn Engine>,
    known: Mutex<HashMap<String, Known>>,
    /// Held while suggestions are searched for. A search can take a second
    /// and hundreds of megabytes, so there is one at a time, and one for a
    /// word that is already being searched for waits for what that finds.
    searching: Mutex<()>,
    prepare: SyncSender<String>,
}

#[derive(Clone, Debug, Default)]
struct Known {
    correct: Option<bool>,
    suggestions: Option<Vec<String>>,
}

impl Speller {
    pub fn new(engine: Box<dyn Engine>) -> Arc<Speller> {
        let (prepare, words) = sync_channel(WAITING);
        let speller = Arc::new(Speller {
            engine,
            known: Mutex::default(),
            searching: Mutex::default(),
            prepare,
        });
        let weak = Arc::downgrade(&speller);
        if let Err(e) = std::thread::Builder::new()
            .name("windivvun suggestions".into())
            .spawn(move || prepare_suggestions(&weak, &words))
        {
            error!("no thread to find suggestions on: {e}");
        }
        speller
    }

    /// Whether `word` is spelled correctly. A word that cannot be checked is
    /// taken to be.
    pub fn is_correct(&self, word: &str) -> bool {
        if let Some(correct) = self.known(word).correct {
            return correct;
        }
        match self.engine.is_correct(word) {
            Ok(correct) => {
                self.remember(word, |known| known.correct = Some(correct));
                correct
            }
            Err(e) => {
                error!("a word could not be checked: {e:#}");
                true
            }
        }
    }

    /// Suggestions for `word`, best first, without the word itself.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        if let Some(suggestions) = self.known(word).suggestions {
            return suggestions;
        }
        let _searching = self.searching.lock();
        if let Some(suggestions) = self.known(word).suggestions {
            return suggestions;
        }
        match self.engine.suggest(word) {
            Ok(mut suggestions) => {
                suggestions.retain(|suggestion| suggestion != word);
                suggestions.truncate(OFFERED);
                self.remember(word, |known| known.suggestions = Some(suggestions.clone()));
                suggestions
            }
            Err(e) => {
                error!("no suggestions could be found: {e:#}");
                Vec::new()
            }
        }
    }

    /// Finds the suggestions for `word` in the background, since they are
    /// likely to be asked for, and slow to find.
    pub fn prepare(&self, word: &str) {
        if self.known(word).suggestions.is_none() {
            // Full, it leaves the word for when its suggestions are asked for.
            let _ = self.prepare.try_send(word.to_string());
        }
    }

    fn known(&self, word: &str) -> Known {
        self.known.lock().get(word).cloned().unwrap_or_default()
    }

    fn remember(&self, word: &str, found: impl FnOnce(&mut Known)) {
        let mut known = self.known.lock();
        if known.len() >= REMEMBERED && !known.contains_key(word) {
            known.clear();
        }
        found(known.entry(word.to_string()).or_default());
    }
}

/// Ends when the speller is dropped, and the sender in it.
fn prepare_suggestions(speller: &Weak<Speller>, words: &Receiver<String>) {
    for word in words {
        let Some(speller) = speller.upgrade() else {
            break;
        };
        speller.suggest(&word);
    }
    debug!("a speller is no longer used");
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use anyhow::{Result, bail};

    use super::*;

    /// Knows its own words, suggests every one of them for any other, and
    /// counts what it is asked.
    #[derive(Default)]
    pub(crate) struct Words {
        pub words: Vec<&'static str>,
        pub checks: Arc<AtomicUsize>,
        pub searches: Arc<AtomicUsize>,
    }

    impl Engine for Words {
        fn is_correct(&self, word: &str) -> Result<bool> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            Ok(self.words.contains(&word))
        }

        fn suggest(&self, _word: &str) -> Result<Vec<String>> {
            self.searches.fetch_add(1, Ordering::SeqCst);
            Ok(self.words.iter().map(|word| word.to_string()).collect())
        }
    }

    struct Broken;

    impl Engine for Broken {
        fn is_correct(&self, _word: &str) -> Result<bool> {
            bail!("broken")
        }

        fn suggest(&self, _word: &str) -> Result<Vec<String>> {
            bail!("broken")
        }
    }

    #[test]
    fn a_word_is_checked_and_searched_for_once() {
        let engine = Words {
            words: vec!["beana", "bussá"],
            ..Words::default()
        };
        let (checks, searches) = (engine.checks.clone(), engine.searches.clone());
        let speller = Speller::new(Box::new(engine));
        for _ in 0..3 {
            assert!(speller.is_correct("beana"));
            assert!(!speller.is_correct("beanna"));
            assert_eq!(speller.suggest("beanna"), ["beana", "bussá"]);
        }
        assert_eq!(checks.load(Ordering::SeqCst), 2);
        assert_eq!(searches.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_word_is_not_suggested_for_itself() {
        let engine = Words {
            words: vec!["beana", "bussá"],
            ..Words::default()
        };
        assert_eq!(Speller::new(Box::new(engine)).suggest("bussá"), ["beana"]);
    }

    #[test]
    fn only_the_best_suggestions_are_given() {
        let engine = Words {
            words: "a b c d e f g h i j k l m".split(' ').collect(),
            ..Words::default()
        };
        let suggestions = Speller::new(Box::new(engine)).suggest("a");
        assert_eq!(suggestions.join(" "), "b c d e f g h i j k");
    }

    #[test]
    fn a_speller_that_fails_marks_nothing_wrong() {
        let speller = Speller::new(Box::new(Broken));
        assert!(speller.is_correct("beanna"));
        assert_eq!(speller.suggest("beanna"), [""; 0]);
    }

    #[test]
    fn suggestions_are_prepared_in_the_background() {
        let engine = Words {
            words: vec!["beana"],
            ..Words::default()
        };
        let searches = engine.searches.clone();
        let speller = Speller::new(Box::new(engine));
        speller.prepare("beanna");
        let start = Instant::now();
        while speller.known("beanna").suggestions.is_none() {
            assert!(start.elapsed() < Duration::from_secs(10), "never prepared");
            std::thread::yield_now();
        }
        speller.suggest("beanna");
        assert_eq!(searches.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_word_asked_for_while_it_is_searched_for_is_searched_for_once() {
        struct Slow(Arc<AtomicUsize>);

        impl Engine for Slow {
            fn is_correct(&self, _word: &str) -> Result<bool> {
                Ok(false)
            }

            fn suggest(&self, _word: &str) -> Result<Vec<String>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(50));
                Ok(vec!["beana".into()])
            }
        }

        let searches = Arc::new(AtomicUsize::new(0));
        let speller = Speller::new(Box::new(Slow(searches.clone())));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(speller.suggest("beanna"), ["beana"]));
            }
        });
        assert_eq!(searches.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_speller_forgets_rather_than_growing_without_end() {
        let speller = Speller::new(Box::new(Words::default()));
        for i in 0..REMEMBERED + 5 {
            speller.is_correct(&i.to_string());
        }
        assert!(speller.known.lock().len() <= REMEMBERED);
    }
}
