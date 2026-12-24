//! The language tags a speller serves.
//!
//! A bundle or an old speller is named for its language, `se.drb`, but
//! Windows asks for a language by the tag it has for it. For one it knows,
//! that is `se-NO`, which it finds itself from `se` or `se-Latn-NO`. For any
//! other it is the tag of the user's keyboard, whole: `vro-Latn`,
//! `mhr-Cyrl-RU`. So each speller is registered under every tag Windows may
//! ask for it by.

/// The regions a language serves besides the one Windows gives it. Windows
/// resolves `se` to `se-NO` alone; the other languages are ones it does not
/// know, whose keyboards name a region.
const REGIONS: [(&str, &[&str]); 42] = [
    ("aan", &["BR"]),
    ("apu", &["BR"]),
    ("bgs", &["US"]),
    ("bla", &["US"]),
    ("bwi", &["BR"]),
    ("dag", &["GH"]),
    ("esu", &["US"]),
    ("fit", &["SE"]),
    ("fkv", &["NO"]),
    ("gur", &["US"]),
    ("gvp", &["BR"]),
    ("hdn", &["CA"]),
    ("kio", &["US"]),
    ("krl", &["FI"]),
    ("lut", &["US"]),
    ("mhr", &["RU"]),
    ("mns", &["RU"]),
    ("moe", &["CA", "US"]),
    ("mpu", &["BR"]),
    ("myu", &["BR"]),
    ("pad", &["BR"]),
    ("pur", &["BR"]),
    ("rmn", &["SE"]),
    ("se", &["NO", "SE", "FI"]),
    ("sjd", &["RU"]),
    ("sje", &["SE"]),
    ("sju", &["NO"]),
    ("skf", &["BR"]),
    ("sma", &["NO", "SE", "FI"]),
    ("smj", &["NO", "SE", "FI"]),
    ("smn", &["NO", "SE", "FI"]),
    ("sms", &["NO", "SE", "FI"]),
    ("tau", &["US"]),
    ("tkl", &["US"]),
    ("tqb", &["BR"]),
    ("tqn", &["US"]),
    ("txi", &["BR"]),
    ("tyv", &["RU"]),
    ("udu", &["US"]),
    ("wac", &["US"]),
    ("waw", &["BR"]),
    ("wyr", &["BR"]),
];

/// The languages whose main speller is in Cyrillic script, of those Windows
/// does not know.
const CYRILLIC: [&str; 22] = [
    "bxr", "ckt", "evn", "kca", "khk", "kjh", "koi", "kpv", "mdf", "mhr", "mns", "mrj", "myv",
    "nio", "rue", "sel", "sjd", "sjt", "tyv", "udm", "xal", "yrk",
];

/// The script of the main speller of `language`, as its keyboards name it.
/// Quenya's is a transcription of its own, beside a speller in Latin script.
fn script(language: &str) -> &'static str {
    if CYRILLIC.iter().any(|l| same(l, language)) {
        "Cyrl"
    } else if same(language, "qya") {
        "Latq"
    } else {
        "Latn"
    }
}

/// The tags one speller serves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Served {
    /// The tags of its own language.
    pub own: Vec<String>,
    /// The tags it serves only where no speller has them as its own:
    /// `et-x-plamk` stands in for `et-EE`.
    pub stands_in: Vec<String>,
}

/// The tags served by a speller whose file is named `stem`. `declared` are the
/// tags a bundle says it serves, and `resolve` finds the tag Windows knows a
/// language by, as `ResolveLocaleName` does, or `None` for a language it does
/// not know.
///
/// A variant of a language is one of its own, by its own tag, whether another
/// script (`crk-Cans`) or private use (`crk-x-macron`) sets it apart. One of
/// private use also stands in for the language it is a variant of. One in
/// another script does not, as none of its words are written the same.
pub fn served(stem: &str, declared: &[String], resolve: impl Fn(&str) -> Option<String>) -> Served {
    let tag = stem.replace('_', "-");
    let declared: Vec<String> = declared.iter().map(|tag| tag.replace('_', "-")).collect();
    let (mut own, mut stands_in) = match variant_of(&tag) {
        Some(language) => {
            let mut own = vec![tag.clone()];
            if is_bare(language) && resolve(language).is_none() {
                let variant = &tag[language.len()..];
                own.push(format!("{language}-{}{variant}", script(language)));
            }
            (own, tags_of(language, &declared, &resolve))
        }
        None => (tags_of(&tag, &declared, &resolve), Vec::new()),
    };
    // Every bundle of a language may declare the same regions, and they are
    // the language's, not a variant's.
    for declared in declared {
        if is_bare(&tag) || refines(&declared, &tag) {
            own.push(declared);
        } else {
            stands_in.push(declared);
        }
    }
    let own = unique(own, &[]);
    let stands_in = unique(stands_in, &own);
    Served { own, stands_in }
}

/// The language a tag with a private-use part is a variant of, `et` for
/// `et-x-plamk`. `None` for any other tag, and for one that is private use
/// from the start.
fn variant_of(tag: &str) -> Option<&str> {
    let at = tag.to_ascii_lowercase().find("-x-")?;
    (at > 0).then(|| &tag[..at])
}

/// Whether `tag` is a language alone, with no script, region or variant.
fn is_bare(tag: &str) -> bool {
    !tag.contains('-')
}

/// Whether `tag` is `of`, or says more of it: `crk-Cans-CA` of `crk-Cans`.
fn refines(tag: &str, of: &str) -> bool {
    let (tag, of) = (tag.to_ascii_lowercase(), of.to_ascii_lowercase());
    tag.strip_prefix(&of)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// The tags of `tag`, which has no private-use part.
///
/// For a language alone, they are the one Windows knows it by, or `tag` itself
/// and with its script if it knows none, and each of its regions, with its
/// script and without. The regions are those of [`REGIONS`], and for a
/// language Windows does not know those that are `declared` too.
///
/// Any other tag is itself. Windows may resolve one it does not know by
/// leaving parts of it out, `nn-Runr` to `nn-NO`, which is another language.
fn tags_of(
    tag: &str,
    declared: &[String],
    resolve: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let resolved = resolve(tag);
    if !is_bare(tag) {
        let refined = resolved.filter(|resolved| refines(resolved, tag));
        return [tag.to_string()].into_iter().chain(refined).collect();
    }

    let script = script(tag);
    let mut regions: Vec<&str> = REGIONS
        .iter()
        .filter(|(language, _)| same(language, tag))
        .flat_map(|(_, regions)| *regions)
        .copied()
        .collect();
    let mut tags = match resolved {
        Some(resolved) => vec![resolved],
        None => {
            regions.extend(declared.iter().filter_map(|declared| region(declared, tag)));
            vec![tag.to_string(), format!("{tag}-{script}")]
        }
    };
    for region in regions {
        tags.push(format!("{tag}-{script}-{region}"));
        tags.push(format!("{tag}-{region}"));
    }
    tags
}

/// The region of `tag`, if it is `language` in a region and no more:
/// `RU` of `mhr-RU`.
fn region<'a>(tag: &'a str, language: &str) -> Option<&'a str> {
    let (of, region) = tag.split_once('-')?;
    let is_region = match region.len() {
        2 => region.bytes().all(|b| b.is_ascii_alphabetic()),
        3 => region.bytes().all(|b| b.is_ascii_digit()),
        _ => false,
    };
    (same(of, language) && is_region).then_some(region)
}

/// `tags` without the ones that repeat, or are in `taken`, in any case.
fn unique(tags: Vec<String>, taken: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for tag in tags {
        if !kept.iter().chain(taken).any(|k| same(k, &tag)) {
            kept.push(tag);
        }
    }
    kept
}

/// Whether two tags are the same language. Language tags have no case.
pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stand-in for `ResolveLocaleName`, which gives a language's default
    /// region and drops the parts of a tag it does not know.
    pub(crate) fn windows(tag: &str) -> Option<String> {
        let resolved = match tag.split('-').next()? {
            "se" => "se-NO",
            "sma" => "sma-SE",
            "smj" => "smj-SE",
            "smn" => "smn-FI",
            "sms" => "sms-FI",
            "et" => "et-EE",
            "fo" => "fo-FO",
            "kl" => "kl-GL",
            "nn" => "nn-NO",
            "tt" => "tt-RU",
            _ => return None,
        };
        Some(resolved.to_string())
    }

    fn own(stem: &str) -> Vec<String> {
        let served = served(stem, &[], windows);
        assert_eq!(served.stands_in, [""; 0], "{stem}");
        served.own
    }

    #[test]
    fn every_tag_1_5_0_registered_is_kept() {
        assert_eq!(
            own("se"),
            [
                "se-NO",
                "se-Latn-NO",
                "se-Latn-SE",
                "se-SE",
                "se-Latn-FI",
                "se-FI"
            ]
        );
        assert_eq!(
            own("sma"),
            [
                "sma-SE",
                "sma-Latn-NO",
                "sma-NO",
                "sma-Latn-SE",
                "sma-Latn-FI",
                "sma-FI"
            ]
        );
        assert_eq!(own("kl"), ["kl-GL"]);
        assert_eq!(own("vro")[0], "vro");
    }

    /// These regions have no speller of their own: their language's serves
    /// them.
    #[test]
    fn a_language_serves_its_regions() {
        for region in ["smj-SE", "smj-NO", "smj-Latn-NO"] {
            assert!(own("smj").contains(&region.to_string()), "{region}");
        }
        assert!(own("fkv").contains(&"fkv-NO".to_string()));
    }

    /// The tags our keyboards have in Windows, which it asks for the speller
    /// of a language it does not know by, whole.
    #[test]
    fn a_language_windows_does_not_know_is_found_by_its_keyboards_tag() {
        for (stem, keyboard) in [
            ("aan", "aan-Latn-BR"),
            ("crk", "crk-Latn"),
            ("crk-Cans", "crk-Cans"),
            ("crk-x-macron", "crk-Latn-x-macron"),
            ("fkv", "fkv-Latn-NO"),
            ("mdf", "mdf-Cyrl"),
            ("mhr", "mhr-Cyrl-RU"),
            ("moe", "moe-Latn-CA"),
            ("moe", "moe-Latn-US"),
            ("sjd", "sjd-Cyrl-RU"),
            ("vro", "vro-Latn"),
            ("yrk", "yrk-Cyrl"),
        ] {
            let served = served(stem, &[], windows);
            assert!(served.own.contains(&keyboard.to_string()), "{keyboard}");
        }
    }

    #[test]
    fn a_region_a_bundle_declares_is_offered_with_its_script() {
        let declared = ["udm-RU", "udm-Latn", "olo-FI"].map(String::from);
        assert_eq!(
            served("udm", &declared, windows).own,
            [
                "udm",
                "udm-Cyrl",
                "udm-Cyrl-RU",
                "udm-RU",
                "udm-Latn",
                "olo-FI"
            ]
        );
    }

    /// The stand-in for Windows drops the script it does not know, as Windows
    /// does, and what is left is the language in its usual one.
    #[test]
    fn a_variant_in_another_script_is_a_language_of_its_own() {
        for tag in ["nn-Runr", "tt-Latn", "crk-Cans", "tlh-Piqd", "xwo-Mong"] {
            assert_eq!(own(tag), [tag]);
        }
    }

    #[test]
    fn a_variant_windows_knows_the_region_of_is_offered_with_it_too() {
        let resolve = |tag: &str| Some(format!("{tag}-CA"));
        let served = served("crk-Cans", &[], resolve);
        assert_eq!(served.own, ["crk-Cans", "crk-Cans-CA"]);
        assert_eq!(served.stands_in, [""; 0]);
    }

    /// The variants of a language are built with its manifest, which declares
    /// the regions of the language.
    #[test]
    fn a_region_a_variant_declares_is_its_languages_first() {
        let declared = ["fkv-NO"].map(String::from);
        let served = |stem| super::served(stem, &declared, windows);
        let language = ["fkv", "fkv-Latn", "fkv-Latn-NO", "fkv-NO"];
        assert_eq!(served("fkv").own, language);
        assert_eq!(served("fkv-x-Jok").own, ["fkv-x-Jok", "fkv-Latn-x-Jok"]);
        assert_eq!(served("fkv-x-Jok").stands_in, language);
    }

    /// Windows asks for specific languages, never neutral ones, so `se` is
    /// not offered beside `se-NO`.
    #[test]
    fn a_language_windows_knows_is_not_offered_without_its_region() {
        assert!(!own("se").contains(&"se".to_string()));
        assert!(!own("kl").contains(&"kl".to_string()));
    }

    #[test]
    fn the_tags_a_bundle_declares_are_added_once() {
        let declared = ["fo-FO", "fo_DK"].map(String::from);
        assert_eq!(served("fo", &declared, windows).own, ["fo-FO", "fo-DK"]);
        let declared = ["sjd-RU"].map(String::from);
        assert_eq!(
            served("sjd", &declared, windows).own,
            ["sjd", "sjd-Cyrl", "sjd-Cyrl-RU", "sjd-RU"]
        );
    }

    #[test]
    fn a_private_use_variant_keeps_its_tag_and_stands_in_for_its_language() {
        let served = served("et-x-plamk", &[], windows);
        assert_eq!(served.own, ["et-x-plamk"]);
        assert_eq!(served.stands_in, ["et-EE"]);
    }

    #[test]
    fn a_variant_of_a_language_windows_does_not_know_stands_in_for_its_bare_tag() {
        let served = served("rmu-x-testing", &[], windows);
        assert_eq!(served.own, ["rmu-x-testing", "rmu-Latn-x-testing"]);
        assert_eq!(served.stands_in, ["rmu", "rmu-Latn"]);
    }

    #[test]
    fn a_wholly_private_tag_is_only_itself() {
        assert_eq!(own("x-divvun"), ["x-divvun"]);
    }

    #[test]
    fn underscores_and_case_do_not_matter() {
        assert_eq!(served("et_X_plamk", &[], windows).stands_in, ["et-EE"]);
        assert!(same("se-latn-no", "se-Latn-NO"));
    }
}
