//! What the installer may touch, read from its manifest.

use toml::{Table, Value};

/// The folder every language's proofing installer writes to, and every
/// program that uses bundles reads.
const SHARED: &str = "#{commonappdata}/Divvun/Proofing";

fn manifest() -> Table {
    include_str!("../installer/outto.toml")
        .replace("@VERSION@", env!("CARGO_PKG_VERSION"))
        .parse()
        .unwrap()
}

/// Every string in `value`, with the keys that lead to it.
fn strings(value: &Value, at: &str) -> Vec<(String, String)> {
    match value {
        Value::String(string) => vec![(at.to_string(), string.clone())],
        Value::Array(values) => values.iter().flat_map(|v| strings(v, at)).collect(),
        Value::Table(table) => table
            .iter()
            .flat_map(|(key, value)| strings(value, &format!("{at}.{key}")))
            .collect(),
        _ => Vec::new(),
    }
}

/// It lets the sandboxed host read the folder, and does nothing else there:
/// no file is put in it, and nothing in it is replaced, pruned or removed.
#[test]
fn the_shared_folder_is_only_opened_to_the_host() {
    let manifest = manifest();
    let named: Vec<_> = strings(&Value::Table(manifest.clone()), "")
        .into_iter()
        .filter(|(_, value)| {
            let value = value.replace('\\', "/").to_ascii_lowercase();
            value.contains("commonappdata") || value.contains("programdata")
        })
        .collect();
    assert_eq!(named, [(".dirs.path".to_string(), SHARED.to_string())]);

    let [permission] = manifest["dirs"][0]["permissions"]
        .as_array()
        .unwrap()
        .as_slice()
    else {
        panic!("more than one permission");
    };
    // ALL APPLICATION PACKAGES, by its SID, since its name is translated.
    assert_eq!(permission["identity"].as_str(), Some("*S-1-15-2-1"));
    assert_eq!(permission["access"].as_str(), Some("read_execute"));
    assert!(manifest.get("uninstall").is_none());
}

/// Windows and its users know the provider by these, whatever its version.
#[test]
fn the_provider_is_registered_as_it_always_was() {
    const CLSID: &str = "{E45885BF-50CB-4F8F-9B19-95767EAF0F5C}";

    let manifest = manifest();
    let values: Vec<_> = manifest["registry"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|entry| {
            let key = entry["key"].as_str().unwrap();
            entry["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |value| {
                    let name = value["name"].as_str().unwrap();
                    (
                        key.replace(CLSID, "<clsid>"),
                        name,
                        value["data"].as_str().unwrap(),
                    )
                })
        })
        .collect();
    let has = |key: &str, name: &str, data: &str| {
        assert!(
            values.contains(&(key.to_string(), name, data)),
            "{key} has no {name:?} = {data}"
        );
    };
    has(
        r"SOFTWARE\Classes\CLSID\<clsid>",
        "",
        "WinDivvun Spell Checking Service",
    );
    has(r"SOFTWARE\Classes\CLSID\<clsid>", "AppId", CLSID);
    has(
        r"SOFTWARE\Classes\CLSID\<clsid>\InProcServer32",
        "ThreadingModel",
        "Both",
    );
    has(
        r"SOFTWARE\Microsoft\Spelling\Spellers\Divvun",
        "CLSID",
        CLSID,
    );
    has(
        r"SOFTWARE\WOW6432Node\Microsoft\Spelling\Spellers\Divvun",
        "CLSID",
        CLSID,
    );

    let (_, _, dll) = values
        .iter()
        .find(|(key, name, _)| key.ends_with("InProcServer32") && name.is_empty())
        .unwrap();
    for file in manifest["files"].as_array().unwrap() {
        let installed = format!("{}/windivvun.dll", file["dest"].as_str().unwrap());
        assert_eq!(installed.replace('/', r"\"), *dll);
    }
}

/// The old spellers are in this folder, below WinDivvun's own.
#[test]
fn the_old_spellers_are_left_alone() {
    for (at, value) in strings(&Value::Table(manifest()), "") {
        if value.contains("Spellers") && !value.starts_with(r"SOFTWARE\") {
            let empties = value.starts_with("/d /c rd ") && !value.contains("/s");
            let registry = value.starts_with(r"delete HKLM\SOFTWARE\");
            assert!(empties || registry, "{at} = {value}");
        }
    }
}
