//! Where spellers are installed.

use std::path::{Path, PathBuf};

/// The directories spellers are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// Where the proofing installers put their bundles, `<tag>.drb`, one for
    /// each language and all in this directory itself. Other programs read
    /// them there too.
    pub bundles: PathBuf,
    /// Where the installers before them put `.zhfst` and `.bhfst` spellers,
    /// at any depth. An earlier directory goes before a later one.
    pub old_spellers: Vec<PathBuf>,
}

impl Places {
    /// The places on this machine, given `%ProgramData%`, `%ProgramFiles%`
    /// and the signed-in user's `%LOCALAPPDATA%`.
    pub fn new(program_data: &Path, program_files: &Path, local_app_data: Option<&Path>) -> Places {
        let user = local_app_data.map(|dir| dir.join("Programs"));
        Places {
            bundles: program_data.join("Divvun").join("Proofing"),
            old_spellers: user
                .iter()
                .map(PathBuf::as_path)
                .chain([program_files])
                .map(|programs| programs.join("WinDivvun").join("Spellers"))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `path` by its components, so that a Windows path compares equal
    /// wherever the test runs.
    fn components(path: &Path) -> Vec<String> {
        path.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    }

    /// The path the proofing installers write to, which every program that
    /// reads bundles has to agree on: divvun-actions'
    /// `actions/proofing/bundle.ts` installs there.
    #[test]
    fn bundles_are_read_from_where_the_proofing_installers_put_them() {
        const INSTALLED: &str = r"%ProgramData%\Divvun\Proofing\<tag>.drb";

        let places = Places::new(
            Path::new("%ProgramData%"),
            Path::new("%ProgramFiles%"),
            None,
        );
        assert_eq!(
            components(&places.bundles.join("<tag>.drb")),
            INSTALLED.split('\\').collect::<Vec<_>>()
        );
    }

    /// Where 1.5.0 looked, the user's directory first.
    #[test]
    fn old_spellers_are_read_from_where_1_5_0_read_them() {
        let places = Places::new(
            Path::new("%ProgramData%"),
            Path::new("%ProgramFiles%"),
            Some(Path::new("%LOCALAPPDATA%")),
        );
        let old: Vec<_> = places
            .old_spellers
            .iter()
            .map(|dir| components(dir).join(r"\"))
            .collect();
        assert_eq!(
            old,
            [
                r"%LOCALAPPDATA%\Programs\WinDivvun\Spellers",
                r"%ProgramFiles%\WinDivvun\Spellers",
            ]
        );
    }
}
