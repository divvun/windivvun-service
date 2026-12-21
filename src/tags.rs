//! The language tags a speller serves.
//!
//! A bundle or an old speller is named for its language, `se.drb`, but
//! Windows asks for the languages it knows itself, `se-NO`, by the exact tag.
//! So each speller is registered under every tag Windows may ask for it by.

/// The languages that serve more regions than the one Windows gives them, and
/// those regions. Windows resolves `se` to `se-NO` alone, and may name a
/// region with a script or without one.
const REGIONS: [(&str, &[&str]); 6] = [
    ("se", &["NO", "SE", "FI"]),
    ("sma", &["NO", "SE", "FI"]),
    ("smn", &["NO", "SE", "FI"]),
    ("sms", &["NO", "SE", "FI"]),
    ("smj", &["NO", "SE", "FI"]),
    ("fkv", &["NO"]),
];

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
    let (mut own, mut stands_in) = match variant_of(&tag) {
        Some(language) => (vec![tag.clone()], tags_of(language, &resolve)),
        None => (tags_of(&tag, &resolve), Vec::new()),
    };
    // Every bundle of a language may declare the same regions, and they are
    // the language's, not a variant's.
    for declared in declared.iter().map(|tag| tag.replace('_', "-")) {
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
/// For a language alone, they are the ones WinDivvun 1.5.0 registered: the
/// one Windows knows it by, or `tag` itself if it knows none, and each of its
/// [`REGIONS`], with a script and without.
///
/// Any other tag is itself. Windows may resolve one it does not know by
/// leaving parts of it out, `nn-Runr` to `nn-NO`, which is another language.
fn tags_of(tag: &str, resolve: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let resolved = resolve(tag);
    if !is_bare(tag) {
        let refined = resolved.filter(|resolved| refines(resolved, tag));
        return [tag.to_string()].into_iter().chain(refined).collect();
    }
    let mut tags = vec![resolved.unwrap_or_else(|| tag.to_string())];
    for (_, regions) in REGIONS.iter().filter(|(language, _)| same(language, tag)) {
        for region in *regions {
            tags.push(format!("{tag}-Latn-{region}"));
            tags.push(format!("{tag}-{region}"));
        }
    }
    tags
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
        assert_eq!(own("crk"), ["crk"]);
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
        assert_eq!(served("fkv").own, ["fkv", "fkv-Latn-NO", "fkv-NO"]);
        assert_eq!(served("fkv-x-Jok").own, ["fkv-x-Jok"]);
        assert_eq!(
            served("fkv-x-Jok").stands_in,
            ["fkv", "fkv-Latn-NO", "fkv-NO"]
        );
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
        assert_eq!(served("sjd", &declared, windows).own, ["sjd", "sjd-RU"]);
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
        assert_eq!(served.own, ["rmu-x-testing"]);
        assert_eq!(served.stands_in, ["rmu"]);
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
