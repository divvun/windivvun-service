# WinDivvun

Spell checking everywhere in Windows for the languages Divvun makes proofing tools for. It is a provider for the [Windows Spell Checking API](https://learn.microsoft.com/windows/win32/intl/about-the-spell-checker-api), so it serves every program that uses it: Edge, Chrome, Notepad, Mail, and the text boxes of Windows' own apps. Word and LibreOffice have their own spell checking, and don't.

## Which spellers it uses

It reads these, in this order. For any language, the first that has it wins:

| | Files | Installed by |
|---|---|---|
| 1 | `%ProgramData%\Divvun\Proofing\<tag>.drb` | the proofing installers |
| 2 | `%LOCALAPPDATA%\Programs\WinDivvun\Spellers\**\<tag>.zhfst` and `.bhfst` | old speller installers, for one user |
| 3 | `%ProgramFiles%\WinDivvun\Spellers\**\<tag>.zhfst` and `.bhfst` | old speller installers |

- **A bundle always wins over an old speller of the same language.** An old speller goes on being used where there is no bundle, the bundle has no `speller` pipeline, as older ones don't, or it cannot be read.
- Of a bundle, only the `speller` pipeline and the models it names are read. The grammar pipeline and its models never are.
- A bundle is read into memory and closed, so an installer can replace it at any time. While text is being checked, what is installed is looked at again every two seconds, so updates and removals take effect in programs that are already open. A new language is offered to the next program that asks which there are.

A language is offered by every tag Windows may ask for it by:

- One Windows knows, by the tag it has for it: `se.drb` is `se-NO`. Windows finds that itself from `se` and `se-Latn-NO`. The Sámi languages are offered in each of their countries.
- Any other, by its bare tag and by that of its keyboard, which Windows keeps whole: `mhr.drb` is `mhr`, `mhr-Cyrl`, `mhr-RU` and `mhr-Cyrl-RU`. The scripts and regions are in [`src/tags.rs`](src/tags.rs). **A new keyboard that names another script or region needs it added there**, or declared in the bundle.
- By every tag the bundle declares in `drb.locales`.

A variant is a language of its own, by its own tag: `crk-Cans.drb` is `crk-Cans`, and `crk-x-macron.drb` is `crk-x-macron` and `crk-Latn-x-macron`. The table above holds for each variant by itself, so an old `crk-Cans.zhfst` goes on until there is a `crk-Cans.drb`, whatever `crk.drb` there is. A private-use variant also stands in for its language where nothing else is installed for it, as `et-x-plamk` does for `et-EE`.

## How Windows loads it

Only `MsSpellCheckingHost.exe` loads the DLL. The spell checking API starts it in an AppContainer and has it make the provider, whatever program is checking. This has two consequences:

- **Two DLLs are needed, for x64 and for Arm64 Windows.** Windows has that host only for its own architecture. 32-bit programs get the same host, and need only the `Spellers\Divvun` key in their own part of the registry. 32-bit Windows is not supported.
- **Everything it reads must be readable by `ALL APPLICATION PACKAGES`** (`S-1-15-2-1`). Program Files is. `%ProgramData%` is not, so `Divvun\Proofing` has to be granted it, which this installer and the proofing installers both do.

## Building

Rust code that needs no Windows is tested anywhere, and the DLLs cross-build with [cargo-xwin](https://github.com/rust-cross/cargo-xwin):

```sh
cargo test
cargo xwin clippy --all-targets --target x86_64-pc-windows-msvc -- -D warnings
cargo xwin test --target x86_64-pc-windows-msvc     # the COM objects too, in Wine
cargo xwin build --release --target x86_64-pc-windows-msvc
cargo xwin build --release --target aarch64-pc-windows-msvc
```

`cargo run --example check -- --program-data <dir> se "<text>"` checks a text with the bundles in `<dir>\Divvun\Proofing`, and says how long it took.

On Windows, with [outto](https://github.com/divvun/outto) on `PATH`, `scripts/build-installer.ts` makes the installer from the two DLLs. [`installer/outto.toml`](installer/outto.toml) says what it installs and why. It takes over from WinDivvun 1.5.0 and leaves the old spellers, and what Word and LibreOffice use of 1.5.0, as they are.

## Releasing

CI has to:

1. On Linux, run `cargo fmt --check`, `cargo test --locked`, the clippy line above for both targets, and both release builds with `--locked`. Build the tests and examples for x64 too (`cargo xwin test --no-run`, `cargo xwin build --release --examples`), and upload the DLLs, their PDBs, the test programs and `spellcheck.exe`.
2. On Windows x64, run the test programs, which exercise the COM objects and replacing a bundle in use.
3. On Windows, run `deno run -A scripts/build-installer.ts --x64 <dll> --arm64 <dll> --version <version> --output windivvun_<version>_windows.exe --sign <command>`. This needs an outto from 2 November 2026 or later; an older one stops at `x64compatible`.
4. Publish the one installer. Its Add/Remove Programs key is `no.divvun.windivvun`, where 1.5.0's was `{41F71B6E-DE82-433D-8659-7E2D7C3B95E2}_is1`, and it takes `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`.

The spelling host exists only on real Windows, so before a release, on Windows 11 x64 and on Arm64:

1. Install 1.5.0 and an old speller, `se`. Check that `spellcheck.exe se-NO "Mun lean čálinen"` says it is checked by `windivvun`.
2. Install the new version over it, sign out and in, and repeat. *Installed apps* must list WinDivvun once, and Word must still check Northern Sámi.
3. Install the `se` proofing bundle. `icacls "%ProgramData%\Divvun\Proofing\se.drb"` must list `ALL APPLICATION PACKAGES` with read access. `spellcheck.exe se-NO` must still answer. In Process Explorer, `MsSpellCheckingHost.exe` must have `versions\<version>\windivvun.dll` loaded, and be at integrity level *AppContainer*. If its Security tab says it is a *less privileged* one (LPAC), the grant has to be to `S-1-15-2-2` as well.
4. If `spellcheck.exe se-NO` is checked by `MsSpell`, Windows has a Northern Sámi speller of its own and prefers it. The user's choice is in `HKCU\Software\Microsoft\Spelling\Spellers\Ranking`.
5. Type Northern Sámi in Notepad and in Edge with that keyboard and language, and correct a word from the menu. Do the same in a 32-bit program.
6. With Edge open and checking, install a newer `se` bundle with `--no-close-apps`. It must succeed, and the new words must be known within seconds.
7. Uninstall the `se` bundle. `spellcheck.exe se-NO` must fall back to the old speller, or fail if there is none.
8. Install `et-x-plamk`, and check `et-EE` and `et-x-plamk`. Install `crk`, and check `crk`, `crk-Cans` and `crk-x-macron`: `spellcheck.exe` with no arguments must list each. Add the Plains Cree and a Võro keyboard and type with them in Notepad, to see that Windows asks for `crk-Latn`, `crk-Cans` and `vro-Latn`.
9. Install only the old `se` speller and a bundle of another language, and check both.
10. Install the next version while Edge is checking. It must not ask to close anything, and `versions` must hold only the new one after a restart.
11. Uninstall WinDivvun. The bundles in `%ProgramData%\Divvun\Proofing` and the old spellers must be as they were.

## Finding faults

- Event Viewer, *Windows Logs > Application*, source `Microsoft-Windows-Spellchecking-Host`: Windows writes there when it cannot make the provider.
- Make a folder `C:\Program Files\WinDivvun\debug`, and end `MsSpellCheckingHost.exe`. It then logs to `%LOCALAPPDATA%\Packages\microsoft^windows^spellchecking^host\AC\Temp\windivvun.log`. The text being checked is never logged.

## License

Apache-2.0 or MIT, at your option.
