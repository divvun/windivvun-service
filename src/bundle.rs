//! Reading a proofing bundle, `<tag>.drb`, without keeping it open.
//!
//! An installer replaces a bundle by writing over it, which Windows refuses
//! while any process has the file mapped into memory. A bundle is also far
//! larger than its speller: Northern Sámi's is hundreds of megabytes of
//! grammar models beside 33 MB of speller. So this reads the speller's own
//! models out of the archive, and closes it.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path};
use std::time::SystemTime;

use anyhow::{Context, Result, bail, ensure};
use box_format::core::{ArchiveReader, ArchiveWriter};
use box_format::{BoxPath, Compression, FileRecord, HashMap, Record};
use divvun_runtime::ast::{PipelineBundle, PipelineDefinition};

/// The pipeline that checks spelling. It is never the bundle's default one,
/// which checks grammar.
pub const PIPELINE: &str = "speller";

const PIPELINES: &str = "pipeline.json";

/// The archive attribute that lists the language tags a bundle serves.
const LOCALES: &str = "drb.locales";

/// What tells one state of a file from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    pub fn of(path: &Path) -> std::io::Result<Stamp> {
        std::fs::metadata(path).map(|metadata| Stamp::from(&metadata))
    }
}

impl From<&std::fs::Metadata> for Stamp {
    fn from(metadata: &std::fs::Metadata) -> Stamp {
        Stamp {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }
}

/// An open bundle.
pub struct Bundle {
    file: File,
    index: ArchiveReader<'static>,
    pipelines: PipelineBundle,
}

impl Bundle {
    /// Opens the bundle at `path` and reads its index and its pipelines'
    /// definitions, and none of its models.
    pub fn open(path: &Path) -> Result<Bundle> {
        // On Windows, `File::open` lets others write to and delete the file
        // while it is open.
        let mut file = File::open(path)?;
        let index = read_index(&mut file)?;
        let record = find(&index, PIPELINES)?.context("the bundle has no pipeline.json")?;
        let json = read_member(&mut file, &index, record)?;
        let pipelines = PipelineBundle::from_json(serde_json::from_slice(&json)?)
            .context("pipeline.json cannot be read")?;
        Ok(Bundle {
            file,
            index,
            pipelines,
        })
    }

    /// Whether the bundle can check spelling. Those made before the
    /// [`PIPELINE`] existed cannot.
    pub fn has_speller(&self) -> bool {
        self.pipelines.get_pipeline(Some(PIPELINE)).is_some()
    }

    /// The language tags the bundle says it serves, if it says.
    pub fn locales(&self) -> Vec<String> {
        self.index
            .metadata()
            .file_attr(LOCALES)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(String::from)
            .collect()
    }

    /// A bundle of the [`PIPELINE`] alone, in memory, with the models it
    /// names and no others.
    pub fn speller(&mut self) -> Result<Vec<u8>> {
        let pipeline = self
            .pipelines
            .get_pipeline(Some(PIPELINE))
            .with_context(|| format!("the bundle has no {PIPELINE} pipeline"))?;

        let mut speller = MemoryBox::new(self.index.alignment());
        speller.add(PIPELINES, &serde_json::to_vec(&alone(pipeline))?)?;

        let mut assets = pipeline.assets();
        assets.sort();
        assets.dedup();
        for asset in &assets {
            let members = members(&self.index, asset);
            ensure!(
                !members.is_empty(),
                "the bundle has no {}, which its {PIPELINE} pipeline needs",
                asset.display()
            );
            for (path, record) in members {
                let bytes = read_member(&mut self.file, &self.index, record)
                    .with_context(|| format!("{path} cannot be read"))?;
                speller.add(&path, &bytes)?;
            }
        }
        speller.finish()
    }
}

/// The pipelines of a bundle whose only one is `pipeline`.
fn alone(pipeline: &PipelineDefinition) -> PipelineBundle {
    PipelineBundle {
        version: 1,
        default: PIPELINE.to_string(),
        pipelines: [(PIPELINE.to_string(), pipeline.clone())]
            .into_iter()
            .collect(),
    }
}

fn read_index(file: &mut File) -> Result<ArchiveReader<'static>> {
    let mut head = [0; 32];
    file.read_exact(&mut head)
        .context("the file is too short to be a bundle")?;
    let header = match ArchiveReader::parse_header(&head) {
        Ok(header) => header,
        Err(e) => bail!("the file is not a bundle: {e:?}"),
    };
    let trailer = header.trailer.context("the bundle is incomplete")?.get();
    let length = file.metadata()?.len();
    ensure!(trailer < length, "the bundle is cut short");
    let index = read_at(file, trailer, length - trailer)?;
    let metadata = ArchiveReader::parse_metadata(&index, header.version)
        .context("the bundle's index cannot be read")?;
    Ok(ArchiveReader::new(header, metadata, 0).into_owned())
}

fn read_at(file: &mut File, offset: u64, length: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![0; usize::try_from(length)?];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_member(
    file: &mut File,
    index: &ArchiveReader<'_>,
    record: &FileRecord<'_>,
) -> Result<Vec<u8>> {
    let (offset, length) = index.file_location(record)?;
    let size = file.metadata()?.len();
    ensure!(
        offset.checked_add(length).is_some_and(|end| end <= size),
        "the bundle is cut short"
    );
    let bytes = read_at(file, offset, length)?;
    match record.compression {
        Compression::Stored => Ok(bytes),
        _ => Ok(index.decompress(record, &bytes)?),
    }
}

fn find<'a>(
    index: &'a ArchiveReader<'static>,
    path: &str,
) -> Result<Option<&'a FileRecord<'static>>> {
    let path = BoxPath::new(path).map_err(|e| anyhow::anyhow!("{path}: {e:?}"))?;
    Ok(index.find(&path).and_then(Record::as_file))
}

/// The file at `asset`, or every file in it if it is a directory, as a THFST
/// model is, each with its path separated by `/`.
fn members<'a>(
    index: &'a ArchiveReader<'static>,
    asset: &Path,
) -> Vec<(String, &'a FileRecord<'static>)> {
    let wanted = asset
        .components()
        .filter_map(|part| match part {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    let inside = format!("{wanted}/");
    index
        .iter()
        .filter_map(|item| {
            let path = item.path.iter().collect::<Vec<_>>().join("/");
            let record = item.record.as_file()?;
            (path == wanted || path.starts_with(&inside)).then_some((path, record))
        })
        .collect()
}

/// A box archive made in memory, its members stored as they are.
struct MemoryBox {
    bytes: Vec<u8>,
    writer: ArchiveWriter,
}

impl MemoryBox {
    fn new(alignment: u32) -> MemoryBox {
        let writer = ArchiveWriter::with_alignment(alignment);
        MemoryBox {
            bytes: writer.encode_header().to_vec(),
            writer,
        }
    }

    fn add(&mut self, path: &str, contents: &[u8]) -> Result<()> {
        let path = BoxPath::new(path).map_err(|e| anyhow::anyhow!("{path}: {e:?}"))?;
        if let Some(parent) = path.parent() {
            self.writer.mkdir_all(parent.into_owned(), HashMap::new())?;
        }
        let at = self.writer.next_write_addr();
        let length = contents.len() as u64;
        self.bytes.resize(usize::try_from(at.get())?, 0);
        self.bytes.extend_from_slice(contents);
        self.writer.advance_position(length)?;
        self.writer.insert_file(
            path.into_owned(),
            Compression::Stored,
            at,
            length,
            length,
            HashMap::new(),
        )?;
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        let (trailer, index) = self.writer.finish()?;
        self.bytes.resize(usize::try_from(trailer)?, 0);
        self.bytes.extend_from_slice(&index);
        let header = self.writer.encode_header();
        self.bytes[..header.len()].copy_from_slice(&header);
        Ok(self.bytes)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const ALPHABET: [&str; 5] = ["@_EPSILON_SYMBOL_@", "c", "a", "t", "k"];

    /// An arc of a transducer: its input and output, the state it goes to and
    /// its weight.
    type Arc = (u16, u16, u32, f32);

    fn symbol(letter: char) -> u16 {
        ALPHABET
            .iter()
            .position(|symbol| *symbol == letter.to_string())
            .expect("words are of the letters c, a, t and k") as u16
    }

    /// The files of a THFST transducer, each state being its weight if it is
    /// final and its arcs, of which no two have the same input unless they
    /// are next to each other.
    fn thfst(states: &[(Option<f32>, Vec<Arc>)]) -> [(&'static str, Vec<u8>); 3] {
        const TARGET_TABLE: u32 = 0x8000_0000;
        let entry = |table: &mut Vec<u8>, symbol: u16, target: u32| {
            table.extend(symbol.to_le_bytes());
            table.extend(0u16.to_le_bytes());
            table.extend(target.to_le_bytes());
        };
        let width = ALPHABET.len() as u32 + 1;
        let (mut index, mut transition, mut count) = (Vec::new(), Vec::new(), 0);
        for (weight, arcs) in states {
            entry(&mut index, 0xFFFF, weight.map_or(u32::MAX, f32::to_bits));
            for symbol in 0..ALPHABET.len() as u16 {
                match arcs.iter().position(|arc| arc.0 == symbol) {
                    Some(at) => entry(&mut index, symbol, TARGET_TABLE + count + at as u32),
                    None => entry(&mut index, 0xFFFF, u32::MAX),
                }
            }
            for (input, output, target, weight) in arcs {
                transition.extend(input.to_le_bytes());
                transition.extend(output.to_le_bytes());
                transition.extend((target * width).to_le_bytes());
                transition.extend(weight.to_bits().to_le_bytes());
            }
            count += arcs.len() as u32;
        }
        let symbols: serde_json::Map<_, _> = ALPHABET
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, symbol)| (symbol.to_string(), i.into()))
            .collect();
        let alphabet = serde_json::json!({
            "key_table": ALPHABET,
            "initial_symbol_count": ALPHABET.len(),
            "flag_state_size": 0,
            "length": ALPHABET.len(),
            "string_to_symbol": symbols,
            "operations": {},
            "identity_symbol": null,
            "unknown_symbol": null,
        });
        [
            ("alphabet", alphabet.to_string().into_bytes()),
            ("index", index),
            ("transition", transition),
        ]
    }

    /// A lexicon of `word` alone.
    fn lexicon(word: &str) -> [(&'static str, Vec<u8>); 3] {
        let mut states: Vec<_> = word
            .chars()
            .map(symbol)
            .zip(1..)
            .map(|(letter, next)| (None, vec![(letter, letter, next, 0.0)]))
            .collect();
        states.push((Some(0.0), Vec::new()));
        thfst(&states)
    }

    /// An error model that may make a `k` a `c`.
    fn mutator() -> [(&'static str, Vec<u8>); 3] {
        let mut arcs: Vec<Arc> = (1..ALPHABET.len() as u16).map(|s| (s, s, 0, 0.0)).collect();
        arcs.push((symbol('k'), symbol('c'), 0, 5.0));
        thfst(&[(Some(0.0), arcs)])
    }

    fn archive(members: Vec<(String, Vec<u8>)>, locales: Option<&str>) -> Vec<u8> {
        let mut archive = MemoryBox::new(8);
        for (path, contents) in members {
            archive.add(&path, &contents).unwrap();
        }
        if let Some(locales) = locales {
            archive
                .writer
                .set_file_attr(LOCALES, box_format::AttrValue::String(locales))
                .unwrap();
        }
        archive.finish().unwrap()
    }

    fn model(name: &str, files: [(&'static str, Vec<u8>); 3]) -> Vec<(String, Vec<u8>)> {
        files
            .map(|(file, contents)| (format!("{name}/{file}"), contents))
            .into()
    }

    /// The models that know `word` alone, and may make a `k` a `c`.
    fn models(word: &str) -> Vec<(String, Vec<u8>)> {
        [
            model("acceptor.default.thfst", lexicon(word)),
            model("errmodel.default.thfst", mutator()),
        ]
        .concat()
    }

    /// What the grammar pipeline of the bundles below needs, which is no
    /// grammar at all, so nothing can load it.
    pub const GRAMMAR: &[u8] = b"not a grammar";

    fn definition(module: &str, command: &str, args: &[(&str, &str)]) -> serde_json::Value {
        let args: serde_json::Map<_, _> = args
            .iter()
            .map(|(name, path)| {
                let path = serde_json::json!({ "type": "path", "value": path });
                (name.to_string(), path)
            })
            .collect();
        serde_json::json!({
            "entry": { "value_type": "string" },
            "output": { "ref": "speller" },
            "commands": { "speller": {
                "module": module,
                "command": command,
                "args": args,
                "input": { "ref": "#/entry" },
                "returns": "json",
            } },
        })
    }

    fn drb(word: &str, locales: Option<&str>, speller: bool) -> Vec<u8> {
        let grammar = definition("cg3", "vislcg3", &[("model_path", "grammar.bin")]);
        let mut pipelines = serde_json::json!({ "gram": grammar });
        if speller {
            let models = [
                ("lexicon_path", "acceptor.default.thfst"),
                ("mutator_path", "errmodel.default.thfst"),
            ];
            pipelines[PIPELINE] = definition("spell", "suggest", &models);
        }
        let json = serde_json::json!({ "version": 1, "default": "gram", "pipelines": pipelines });
        let mut members = vec![
            (PIPELINES.to_string(), json.to_string().into_bytes()),
            ("grammar.bin".to_string(), GRAMMAR.to_vec()),
        ];
        members.extend(models(word));
        archive(members, locales)
    }

    /// A bundle whose default pipeline checks grammar, and whose speller
    /// knows `word` alone.
    pub fn bundle(word: &str, locales: Option<&str>) -> Vec<u8> {
        drb(word, locales, true)
    }

    /// A bundle made before they had a `speller` pipeline.
    pub fn grammar_only(word: &str) -> Vec<u8> {
        drb(word, None, false)
    }

    /// An old `.bhfst` speller that knows `word` alone.
    pub fn old_speller(word: &str) -> Vec<u8> {
        archive(models(word), None)
    }

    fn open(bytes: &[u8]) -> Result<Bundle> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("se.drb");
        std::fs::write(&path, bytes)?;
        Bundle::open(&path)
    }

    #[test]
    fn the_index_tells_what_a_bundle_is_for() {
        let bundle = open(&bundle("cat", Some("se-NO, se-SE,"))).unwrap();
        assert!(bundle.has_speller());
        assert_eq!(bundle.locales(), ["se-NO", "se-SE"]);

        let grammar_only = open(&grammar_only("cat")).unwrap();
        assert!(!grammar_only.has_speller());
        assert_eq!(grammar_only.locales(), [""; 0]);
    }

    /// Whatever is not taken out of the bundle cannot be loaded from it.
    #[test]
    fn only_the_speller_is_taken_out_of_a_bundle() {
        let speller = open(&bundle("cat", None)).unwrap().speller().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("speller.drb");
        std::fs::write(&path, &speller).unwrap();

        let taken = Bundle::open(&path).unwrap();
        assert_eq!(taken.pipelines.list_pipelines(), [PIPELINE]);
        assert_eq!(taken.pipelines.default, PIPELINE);
        assert!(members(&taken.index, Path::new("grammar.bin")).is_empty());
        let holds = |bytes: &[u8]| speller.windows(bytes.len()).any(|window| window == bytes);
        assert!(!holds(GRAMMAR));
        for model in ["acceptor.default.thfst", "errmodel.default.thfst"] {
            assert_eq!(members(&taken.index, Path::new(model)).len(), 3, "{model}");
        }
    }

    #[test]
    fn a_bundle_with_no_speller_gives_none() {
        let error = open(&grammar_only("cat")).unwrap().speller().unwrap_err();
        assert!(error.to_string().contains("speller"), "{error:#}");
    }

    /// As one is while an installer writes it.
    #[test]
    fn part_of_a_bundle_is_no_bundle() {
        let whole = bundle("cat", None);
        for length in [0, 10, 40, whole.len() / 2, whole.len() - 1] {
            assert!(open(&whole[..length]).is_err(), "{length} bytes");
        }
        let mut unfinished = whole.clone();
        unfinished[40..].fill(0);
        assert!(open(&unfinished).is_err());
        assert!(open(b"PK\x03\x04 not a box archive, but long enough to be one").is_err());
    }
}
