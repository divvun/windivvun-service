//! Checks a text with the spellers installed on this machine, as WinDivvun
//! would, or in directories laid out like one.
//!
//! ```text
//! check [--program-data <dir>] [--program-files <dir>]            lists the languages
//! check [--program-data <dir>] [--program-files <dir>] <tag> <text>
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use windivvun::check::{Correction, Misspellings, Suggestions, suggest};
use windivvun::library::{Language, Library};
use windivvun::places::Places;
use windivvun::wordlists::Wordlists;

fn main() -> Result<()> {
    let mut program_data = std::env::var_os("ProgramData").map(PathBuf::from);
    let mut program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let mut rest = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--program-data" => program_data = args.next().map(PathBuf::from),
            "--program-files" => program_files = args.next().map(PathBuf::from),
            _ => rest.push(arg),
        }
    }
    let places = Places::new(
        &program_data.unwrap_or_default(),
        &program_files.unwrap_or_default(),
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .as_deref(),
    );
    println!("reading {places:#?}");
    let library = Arc::new(Library::new(places, |_| None));

    let [tag, text] = rest.as_slice() else {
        println!("{}", library.languages().join("\n"));
        return Ok(());
    };
    let start = Instant::now();
    let language = Language::open(library, tag).with_context(|| format!("no speller for {tag}"))?;
    println!("loaded in {:?}", start.elapsed());

    let (language, lists) = (Arc::new(language), Arc::new(Wordlists::default()));
    let units: Vec<u16> = text.encode_utf16().collect();
    let start = Instant::now();
    let misspellings: Vec<_> =
        Misspellings::new(language.clone(), lists.clone(), text.clone()).collect();
    println!("checked in {:?}", start.elapsed());
    for misspelling in misspellings {
        let from = misspelling.start as usize;
        let word = String::from_utf16_lossy(&units[from..from + misspelling.length as usize]);
        let start = Instant::now();
        let suggestions = match misspelling.correction {
            Correction::Replace(replacement) => vec![replacement],
            Correction::Suggest => match suggest(&language, &lists, &word) {
                Suggestions::These(suggestions) => suggestions,
                Suggestions::Correct => Vec::new(),
            },
        };
        println!("{from}: {word} -> {suggestions:?} in {:?}", start.elapsed());
    }
    Ok(())
}
