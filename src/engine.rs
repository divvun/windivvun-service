//! What checks words: a bundle's `speller` pipeline, or an old speller.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result};
use divvun_fst::archive;
use divvun_fst::speller::Speller;
use divvun_runtime::ast::{PipelineDefinition, PipelineHandle};
use divvun_runtime::modules::PipelineValue;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use crate::bundle::{self, Bundle};

pub trait Engine: Send + Sync {
    fn is_correct(&self, word: &str) -> Result<bool>;

    /// Suggestions for `word`, best first, whether it is correct or not. They
    /// can take a second to find, where checking a word takes a fraction of a
    /// millisecond.
    fn suggest(&self, word: &str) -> Result<Vec<String>>;
}

/// Loads the speller of the bundle at `path`, which is read and closed.
pub fn open_bundle(path: &Path) -> Result<Box<dyn Engine>> {
    let speller = Bundle::open(path)?.speller()?;
    Ok(Box::new(Pipeline::new(speller)?))
}

/// Loads the old speller at `path`, a `.zhfst` or `.bhfst` archive.
pub fn open_archive(path: &Path) -> Result<Box<dyn Engine>> {
    Ok(Box::new(Archive(archive::open(path)?.speller())))
}

/// Runs the pipelines of every bundle.
static RUNTIME: LazyLock<std::io::Result<Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("windivvun")
        .enable_time()
        .build()
});

fn runtime() -> Result<&'static Runtime> {
    RUNTIME
        .as_ref()
        .map_err(|e| anyhow::anyhow!("no threads to run pipelines on: {e}"))
}

/// A bundle's `speller` pipeline, running twice over the same models, so that
/// checking never waits for suggestions.
struct Pipeline {
    checks: PipelineHandle,
    suggestions: PipelineHandle,
    _bundle: divvun_runtime::bundle::Bundle,
}

/// What `spell.suggest` says of one word of its input.
#[derive(Deserialize)]
struct Report {
    word: String,
    is_correct: bool,
    suggestions: Vec<Suggestion>,
}

#[derive(Deserialize)]
struct Suggestion {
    value: String,
}

impl Pipeline {
    fn new(speller: Vec<u8>) -> Result<Pipeline> {
        runtime()?.block_on(async {
            let bundle =
                divvun_runtime::bundle::Bundle::from_bytes_named(speller, bundle::PIPELINE).await?;
            let checks = json!({ "suggestions": "none" });
            // A search can take 300 MB at its peak, so one runs at a time.
            let suggestions = json!({ "suggestions": "all", "max_concurrent_searches": 1 });
            Ok(Pipeline {
                checks: bundle
                    .create(configured(bundle.definition(), &checks))
                    .await?,
                suggestions: bundle
                    .create(configured(bundle.definition(), &suggestions))
                    .await?,
                _bundle: bundle,
            })
        })
    }
}

/// The configuration that has every `spell.suggest` of `pipeline` run with
/// `settings`.
fn configured(pipeline: &PipelineDefinition, settings: &Value) -> Value {
    pipeline
        .commands
        .iter()
        .filter(|(_, command)| command.module == "spell" && command.command == "suggest")
        .map(|(id, _)| (id.clone(), settings.clone()))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn report(pipeline: &PipelineHandle, text: &str) -> Result<Vec<Report>> {
    let input = PipelineValue::String(text.to_string());
    let output = runtime()?.block_on(async {
        let mut values = pipeline.forward(input).await;
        let first = values.next().await.context("the pipeline gave nothing")??;
        // Read to the end, since dropping a stream before that cancels its
        // input.
        while let Some(rest) = values.next().await {
            rest?;
        }
        anyhow::Ok(first)
    })?;
    serde_json::from_value(output.try_into_json()?)
        .context("the speller pipeline did not give what spell.suggest gives")
}

impl Engine for Pipeline {
    fn is_correct(&self, word: &str) -> Result<bool> {
        Ok(report(&self.checks, word)?
            .iter()
            .all(|report| report.is_correct))
    }

    fn suggest(&self, word: &str) -> Result<Vec<String>> {
        let mut reports = report(&self.suggestions, word)?;
        // Of the words of a phrase, none has suggestions that would replace
        // the whole of it.
        Ok(match reports.as_mut_slice() {
            [report] if report.word == word => std::mem::take(&mut report.suggestions)
                .into_iter()
                .map(|suggestion| suggestion.value)
                .collect(),
            _ => Vec::new(),
        })
    }
}

struct Archive(Arc<dyn Speller + Send + Sync>);

impl Engine for Archive {
    fn is_correct(&self, word: &str) -> Result<bool> {
        Ok(Arc::clone(&self.0).is_correct(word))
    }

    fn suggest(&self, word: &str) -> Result<Vec<String>> {
        Ok(Arc::clone(&self.0)
            .suggest(word)
            .into_iter()
            .map(|suggestion| suggestion.value().to_string())
            .collect())
    }
}
