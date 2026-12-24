//! The spellers installed on this machine, as they come, change and go.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use parking_lot::Mutex;
use tracing::{info, warn};

use crate::bundle::{Bundle, Stamp};
use crate::engine;
use crate::places::Places;
use crate::speller::Speller;
use crate::tags::{self, Served};

/// How long a language goes on with the speller it has before it looks at
/// what is installed again.
const RECHECK: Duration = Duration::from_secs(2);

/// How long a file that could not be read is left alone, unless it changes.
const RETRY: Duration = Duration::from_secs(10);

/// How far below its directory an old speller may be.
const DEPTH: usize = 8;

/// Finds the tag Windows knows a language by.
type Resolve = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct Library {
    places: Places,
    resolve: Resolve,
    bundles: Mutex<HashMap<PathBuf, Latest<Contents>>>,
    spellers: Mutex<HashMap<PathBuf, LatestSpeller>>,
}

type LatestSpeller = Arc<Mutex<Latest<Arc<Speller>>>>;

/// What a bundle's index says of it.
#[derive(Clone, Debug)]
struct Contents {
    has_speller: bool,
    locales: Vec<String>,
}

/// What a file held when it could last be read. While an installer is writing
/// the file, it cannot be, and what it held before stands.
struct Latest<T> {
    value: Option<T>,
    /// The file's state when it was last read or tried, and when that was.
    tried: Option<(Stamp, Instant)>,
    failed: bool,
}

impl<T> Default for Latest<T> {
    fn default() -> Latest<T> {
        Latest {
            value: None,
            tried: None,
            failed: false,
        }
    }
}

impl<T: Clone> Latest<T> {
    /// The value of the file at `path`, which `read` reads if the file has
    /// changed since it was last read.
    fn get(&mut self, path: &Path, read: impl FnOnce() -> Result<T>) -> Option<T> {
        let stamp = Stamp::of(path).ok()?;
        let tried = self
            .tried
            .is_some_and(|(last, at)| last == stamp && !(self.failed && at.elapsed() >= RETRY));
        if !tried {
            let value = read().and_then(|value| {
                ensure!(Stamp::of(path)? == stamp, "it changed while it was read");
                Ok(value)
            });
            self.tried = Some((stamp, Instant::now()));
            self.failed = value.is_err();
            match value {
                Ok(value) => self.value = Some(value),
                Err(e) => warn!("{} cannot be read: {e:#}", path.display()),
            }
        }
        self.value.clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Archive,
    Bundle,
}

#[derive(Clone, Debug)]
struct Installed {
    path: PathBuf,
    kind: Kind,
    served: Served,
}

impl Library {
    /// The spellers in `places`. `resolve` is [`tags::served`]'s.
    pub fn new(
        places: Places,
        resolve: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Library {
        Library {
            places,
            resolve: Box::new(resolve),
            bundles: Mutex::default(),
            spellers: Mutex::default(),
        }
    }

    /// The tag of every language with a speller installed.
    pub fn languages(&self) -> Vec<String> {
        let mut languages: Vec<String> = self
            .installed()
            .into_iter()
            .flat_map(|speller| [speller.served.own, speller.served.stands_in])
            .flatten()
            .collect();
        languages.sort_by_key(|tag| tag.to_ascii_lowercase());
        languages.dedup_by(|a, b| tags::same(a, b));
        languages
    }

    pub fn has(&self, tag: &str) -> bool {
        self.languages().iter().any(|t| tags::same(t, tag))
    }

    /// The speller for `tag`, loaded if it is not yet, or again if its file
    /// has changed.
    ///
    /// A speller of the language itself goes before one of a variant of it,
    /// and then a proofing bundle before an old speller. One that cannot be
    /// loaded gives way to the next.
    pub fn speller(&self, tag: &str) -> Option<Arc<Speller>> {
        let has = |tags: &[String]| tags.iter().any(|t| tags::same(t, tag));
        let mut candidates: Vec<_> = self
            .installed()
            .into_iter()
            .filter(|speller| has(&speller.served.own) || has(&speller.served.stands_in))
            .collect();
        candidates.sort_by_key(|speller| Reverse((has(&speller.served.own), speller.kind)));
        candidates.iter().find_map(|speller| self.load(speller))
    }

    /// Every speller that is installed, the bundles in order of name and then
    /// the old spellers in order of directory and name.
    fn installed(&self) -> Vec<Installed> {
        let mut installed = Vec::new();
        let paths = files(&self.places.bundles, 1, &["drb"]);
        self.bundles.lock().retain(|path, _| paths.contains(path));
        for path in paths {
            let Some(contents) = self.contents(&path) else {
                continue;
            };
            if contents.has_speller {
                installed.extend(self.serving(path, Kind::Bundle, &contents.locales));
            }
        }
        for dir in &self.places.old_spellers {
            for path in files(dir, DEPTH, &["zhfst", "bhfst"]) {
                installed.extend(self.serving(path, Kind::Archive, &[]));
            }
        }

        self.spellers
            .lock()
            .retain(|path, _| installed.iter().any(|speller| speller.path == *path));
        installed
    }

    fn serving(&self, path: PathBuf, kind: Kind, declared: &[String]) -> Option<Installed> {
        let served = tags::served(path.file_stem()?.to_str()?, declared, &self.resolve);
        Some(Installed { path, kind, served })
    }

    /// What the bundle at `path` says of itself, or `None` if it has never
    /// been readable.
    fn contents(&self, path: &Path) -> Option<Contents> {
        let mut bundles = self.bundles.lock();
        let latest = bundles.entry(path.to_path_buf()).or_default();
        latest.get(path, || {
            let bundle = Bundle::open(path)?;
            if !bundle.has_speller() {
                info!("{} has no speller pipeline", path.display());
            }
            Ok(Contents {
                has_speller: bundle.has_speller(),
                locales: bundle.locales(),
            })
        })
    }

    fn load(&self, installed: &Installed) -> Option<Arc<Speller>> {
        let path = &installed.path;
        // Loading one speller does not hold up the others.
        let latest = Arc::clone(self.spellers.lock().entry(path.clone()).or_default());
        latest.lock().get(path, || {
            let engine = match installed.kind {
                Kind::Bundle => engine::open_bundle(path),
                Kind::Archive => engine::open_archive(path),
            }?;
            info!("loaded {}", path.display());
            Ok(Speller::new(engine))
        })
    }
}

/// The files in `dir` with one of `extensions`, in order of name, down to
/// `depth` directories, `dir` being the first.
fn files(dir: &Path, depth: usize, extensions: &[&str]) -> Vec<PathBuf> {
    let Some(deeper) = depth.checked_sub(1) else {
        return Vec::new();
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                warn!("{} cannot be listed: {e}", dir.display());
            }
            return Vec::new();
        }
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            files.extend(self::files(&path, deeper, extensions));
        } else if path
            .extension()
            .is_some_and(|extension| extensions.iter().any(|e| extension.eq_ignore_ascii_case(e)))
        {
            files.push(path);
        }
    }
    files
}

/// A language being checked, with whichever speller is installed for it now.
pub struct Language {
    tag: String,
    library: Option<Arc<Library>>,
    recheck: Duration,
    current: Mutex<Current>,
}

struct Current {
    speller: Option<Arc<Speller>>,
    since: Instant,
}

impl Language {
    /// `None` if no speller for `tag` is installed, or none can be loaded.
    pub fn open(library: Arc<Library>, tag: &str) -> Option<Language> {
        Language::open_rechecking(library, tag, RECHECK)
    }

    /// [`open`](Self::open), looking at what is installed every `recheck`.
    pub fn open_rechecking(
        library: Arc<Library>,
        tag: &str,
        recheck: Duration,
    ) -> Option<Language> {
        let speller = library.speller(tag)?;
        Some(Language {
            tag: tag.to_string(),
            library: Some(library),
            recheck,
            current: Mutex::new(Current {
                speller: Some(speller),
                since: Instant::now(),
            }),
        })
    }

    /// A language whose speller never changes.
    #[cfg(test)]
    pub(crate) fn fixed(tag: &str, speller: Arc<Speller>) -> Language {
        Language {
            tag: tag.to_string(),
            library: None,
            recheck: RECHECK,
            current: Mutex::new(Current {
                speller: Some(speller),
                since: Instant::now(),
            }),
        }
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// The speller to check with, or `None` once the language has been
    /// uninstalled.
    pub fn speller(&self) -> Option<Arc<Speller>> {
        let mut current = self.current.lock();
        if let Some(library) = &self.library
            && current.since.elapsed() >= self.recheck
        {
            current.speller = library.speller(&self.tag);
            current.since = Instant::now();
        }
        current.speller.clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::bundle::tests::{bundle, grammar_only, old_speller};
    use crate::tags::tests::windows;

    /// A machine with nothing installed.
    pub struct Machine {
        root: TempDir,
        pub library: Arc<Library>,
    }

    impl Machine {
        pub fn new() -> Machine {
            let root = tempfile::tempdir().unwrap();
            let places = Places::new(
                &root.path().join("ProgramData"),
                &root.path().join("Program Files"),
                Some(&root.path().join("AppData/Local")),
            );
            let library = Arc::new(Library::new(places, windows));
            Machine { root, library }
        }

        pub fn install(&self, path: &str, contents: impl AsRef<[u8]>) {
            let path = self.root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }

        fn uninstall(&self, path: &str) {
            std::fs::remove_file(self.root.path().join(path)).unwrap();
        }

        fn languages(&self) -> Vec<String> {
            self.library.languages()
        }

        /// Which of `words` the speller for `tag` knows.
        fn knows<'a>(&self, tag: &str, words: &[&'a str]) -> Vec<&'a str> {
            known(&self.library.speller(tag).expect("a speller"), words)
        }
    }

    fn known<'a>(speller: &Speller, words: &[&'a str]) -> Vec<&'a str> {
        words
            .iter()
            .copied()
            .filter(|word| speller.is_correct(word))
            .collect()
    }

    const WORDS: [&str; 3] = ["cat", "tack", "tact"];

    #[test]
    fn a_bundle_checks_and_suggests_with_its_speller_pipeline() {
        let machine = Machine::new();
        assert_eq!(machine.languages(), [""; 0]);
        machine.install(r"ProgramData/Divvun/Proofing/kl.drb", bundle("cat", None));
        assert_eq!(machine.languages(), ["kl-GL"]);

        let speller = machine.library.speller("kl-GL").expect("a speller");
        assert!(speller.is_correct("cat"));
        assert!(speller.is_correct("Cat"));
        assert!(!speller.is_correct("kat"));
        assert_eq!(speller.suggest("kat"), ["cat"]);
        assert!(machine.library.has("KL-gl"));
        assert!(machine.library.speller("kl").is_none());
    }

    #[test]
    fn a_bundle_goes_before_an_old_speller_of_the_same_language() {
        let machine = Machine::new();
        machine.install(
            "Program Files/WinDivvun/Spellers/se/se.bhfst",
            old_speller("tack"),
        );
        assert_eq!(machine.knows("se-NO", &WORDS), ["tack"]);
        machine.install("ProgramData/Divvun/Proofing/se.drb", bundle("cat", None));
        for tag in ["se-NO", "se-SE", "se-Latn-FI"] {
            assert_eq!(machine.knows(tag, &WORDS), ["cat"], "{tag}");
        }
        machine.uninstall("ProgramData/Divvun/Proofing/se.drb");
        assert_eq!(machine.knows("se-NO", &WORDS), ["tack"]);
    }

    #[test]
    fn an_old_speller_goes_on_for_a_language_whose_bundle_has_no_speller() {
        let machine = Machine::new();
        machine.install("ProgramData/Divvun/Proofing/se.drb", grammar_only("cat"));
        assert_eq!(machine.languages(), [""; 0]);
        machine.install(
            "Program Files/WinDivvun/Spellers/se/se.bhfst",
            old_speller("tack"),
        );
        assert_eq!(machine.knows("se-NO", &WORDS), ["tack"]);
    }

    #[test]
    fn an_old_speller_goes_on_for_a_language_whose_bundle_is_broken() {
        let machine = Machine::new();
        let whole = bundle("cat", None);
        machine.install(
            "ProgramData/Divvun/Proofing/se.drb",
            &whole[..whole.len() / 2],
        );
        machine.install(
            "Program Files/WinDivvun/Spellers/se/se.bhfst",
            old_speller("tack"),
        );
        assert_eq!(machine.knows("se-NO", &WORDS), ["tack"]);
    }

    #[test]
    fn the_users_old_speller_goes_before_the_machines() {
        let machine = Machine::new();
        machine.install(
            "Program Files/WinDivvun/Spellers/crk/crk.bhfst",
            old_speller("tack"),
        );
        machine.install(
            "AppData/Local/Programs/WinDivvun/Spellers/crk/crk.bhfst",
            old_speller("tact"),
        );
        assert_eq!(machine.languages(), ["crk", "crk-Latn"]);
        assert_eq!(machine.knows("crk", &WORDS), ["tact"]);
    }

    /// The folder is flat, and other programs keep other things in it.
    #[test]
    fn only_bundles_in_the_folder_itself_are_read() {
        let machine = Machine::new();
        let bundle = bundle("cat", None);
        machine.install("ProgramData/Divvun/Proofing/old/kl.drb", &bundle);
        machine.install("ProgramData/Divvun/Proofing/fo.drb.bak", &bundle);
        machine.install("ProgramData/Divvun/Proofing/.se.drb.outto-pending", &bundle);
        machine.install("ProgramData/Divvun/Proofing/sma.zhfst", old_speller("cat"));
        assert_eq!(machine.languages(), [""; 0]);
    }

    #[test]
    fn the_locales_a_bundle_declares_are_offered() {
        let machine = Machine::new();
        machine.install(
            "ProgramData/Divvun/Proofing/fo.drb",
            bundle("cat", Some("fo-FO,fo-DK")),
        );
        assert_eq!(machine.languages(), ["fo-DK", "fo-FO"]);
        assert_eq!(machine.knows("fo-DK", &WORDS), ["cat"]);
    }

    #[test]
    fn a_variant_gives_way_to_a_speller_of_its_language() {
        let machine = Machine::new();
        machine.install(
            "ProgramData/Divvun/Proofing/et-x-plamk.drb",
            bundle("cat", None),
        );
        assert_eq!(machine.languages(), ["et-EE", "et-x-plamk"]);
        assert_eq!(machine.knows("et-EE", &WORDS), ["cat"]);

        machine.install(
            "Program Files/WinDivvun/Spellers/et/et.bhfst",
            old_speller("tack"),
        );
        assert_eq!(machine.knows("et-EE", &WORDS), ["tack"]);
        assert_eq!(machine.knows("et-x-plamk", &WORDS), ["cat"]);

        machine.install("ProgramData/Divvun/Proofing/et.drb", bundle("tact", None));
        assert_eq!(machine.knows("et-EE", &WORDS), ["tact"]);
    }

    /// The Plains Cree package installs one bundle for each of its variants,
    /// side by side, and its old speller one file for each in one folder.
    #[test]
    fn each_variant_of_a_language_is_found_by_its_own_tag() {
        let machine = Machine::new();
        let old = |name: &str, word| {
            let path = format!("Program Files/WinDivvun/Spellers/crk/{name}.bhfst");
            machine.install(&path, old_speller(word));
        };
        let new = |name: &str, word| {
            let path = format!("ProgramData/Divvun/Proofing/{name}.drb");
            machine.install(&path, bundle(word, None));
        };
        let words = ["cat", "tack", "tact", "act", "at", "tat"];
        let knows = |tag| machine.knows(tag, &words);
        let languages = [
            "crk",
            "crk-Cans",
            "crk-Latn",
            "crk-Latn-x-macron",
            "crk-x-macron",
        ];

        old("crk", "cat");
        old("crk-Cans", "tack");
        old("crk-x-macron", "tact");
        assert_eq!(machine.languages(), languages);
        assert_eq!(knows("crk"), ["cat"]);
        assert_eq!(knows("crk-Cans"), ["tack"]);
        assert_eq!(knows("crk-x-macron"), ["tact"]);

        // Each bundle takes the place of its own variant's old speller alone.
        new("crk", "act");
        assert_eq!(knows("crk"), ["act"]);
        assert_eq!(knows("crk-Cans"), ["tack"]);
        assert_eq!(knows("crk-x-macron"), ["tact"]);
        new("crk-Cans", "at");
        assert_eq!(knows("crk"), ["act"]);
        assert_eq!(knows("crk-Cans"), ["at"]);
        assert_eq!(knows("crk-x-macron"), ["tact"]);
        new("crk-x-macron", "tat");
        assert_eq!(knows("crk-x-macron"), ["tat"]);
        assert_eq!(machine.languages(), languages);

        // One that cannot be read gives way to its own old speller.
        machine.install("ProgramData/Divvun/Proofing/crk-Cans.drb", "not a bundle");
        let library = Arc::new(Library::new(machine.library.places.clone(), windows));
        let speller = library.speller("crk-Cans").unwrap();
        assert_eq!(known(&speller, &words), ["tack"]);
    }

    /// `nn-Runr.drb` comes before `nn.drb` by name, and Windows takes one for
    /// the other.
    #[test]
    fn a_variant_never_takes_the_place_of_its_language() {
        let machine = Machine::new();
        machine.install(
            "ProgramData/Divvun/Proofing/nn-Runr.drb",
            bundle("tack", None),
        );
        assert_eq!(machine.languages(), ["nn-Runr"]);
        machine.install("ProgramData/Divvun/Proofing/nn.drb", bundle("cat", None));
        assert_eq!(machine.languages(), ["nn-NO", "nn-Runr"]);
        assert_eq!(machine.knows("nn-NO", &WORDS), ["cat"]);
        assert_eq!(machine.knows("nn-Runr", &WORDS), ["tack"]);

        let declared = Some("smj-SE,smj-NO");
        machine.install(
            "ProgramData/Divvun/Proofing/smj-x-old.drb",
            bundle("tack", declared),
        );
        machine.install(
            "ProgramData/Divvun/Proofing/smj.drb",
            bundle("cat", declared),
        );
        assert_eq!(machine.knows("smj-SE", &WORDS), ["cat"]);
        assert_eq!(machine.knows("smj-NO", &WORDS), ["cat"]);
    }

    /// Two variants of one language always come in the same order.
    #[test]
    fn of_two_variants_the_first_by_name_stands_in_for_the_language() {
        let machine = Machine::new();
        machine.install(
            "ProgramData/Divvun/Proofing/et-x-utee.drb",
            bundle("tack", None),
        );
        machine.install(
            "ProgramData/Divvun/Proofing/et-x-plamk.drb",
            bundle("cat", None),
        );
        assert_eq!(machine.knows("et-EE", &WORDS), ["cat"]);
        assert_eq!(machine.knows("et-x-utee", &WORDS), ["tack"]);
    }

    #[test]
    fn a_speller_is_loaded_once_however_many_programs_use_it() {
        let machine = Machine::new();
        machine.install("ProgramData/Divvun/Proofing/se.drb", bundle("cat", None));
        let first = machine.library.speller("se-NO").unwrap();
        let second = machine.library.speller("se-SE").unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }

    /// A program keeps what it checks with while languages are installed,
    /// updated and removed.
    #[test]
    fn a_language_in_use_follows_what_is_installed() {
        const PATH: &str = "ProgramData/Divvun/Proofing/se.drb";
        let machine = Machine::new();
        let open = || Language::open_rechecking(machine.library.clone(), "se-NO", Duration::ZERO);
        assert!(open().is_none());

        machine.install(PATH, bundle("cat", None));
        let language = open().unwrap();
        let knows = || known(&language.speller().expect("a speller"), &WORDS);
        assert_eq!(knows(), ["cat"]);

        // Written over in place, first in part, as an installer does it.
        let update = bundle("tact", None);
        machine.install(PATH, &update[..update.len() / 2]);
        assert_eq!(knows(), ["cat"]);
        machine.install(PATH, &update);
        assert_eq!(knows(), ["tact"]);

        machine.uninstall(PATH);
        assert!(language.speller().is_none());
        machine.install(PATH, bundle("tack", None));
        assert_eq!(knows(), ["tack"]);
    }

    /// Windows refuses to replace a file that is open without sharing or
    /// mapped into memory, so an exclusive handle is what an installer needs
    /// at most.
    #[cfg(windows)]
    #[test]
    fn a_bundle_in_use_can_be_replaced() {
        use std::os::windows::fs::OpenOptionsExt;

        const PATH: &str = "ProgramData/Divvun/Proofing/se.drb";
        let machine = Machine::new();
        machine.install(PATH, bundle("cat", None));
        let speller = machine.library.speller("se-NO").unwrap();
        let path = machine.root.path().join(PATH);
        let update = machine.root.path().join("update.drb");
        std::fs::write(&update, bundle("tact", None)).unwrap();

        std::fs::File::options()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .expect("nothing else has it open");
        std::fs::copy(&update, &path).unwrap();
        assert!(speller.is_correct("cat"));
        assert_eq!(machine.knows("se-NO", &WORDS), ["tact"]);
    }
}
