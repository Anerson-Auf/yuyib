//! Version 1 JSON dialogue assets. Register [`DialogueJsonImporter`] explicitly
//! on an [`ImporterRegistry`](yuyib_assets::ImporterRegistry) or keep the source
//! for editing with [`DialogueFile::decode`]. No automatic I/O or scripts.

mod schema;
#[cfg(test)]
mod tests;
mod validation;

use super::{DialogueDefinitionError, DialogueGraph};
pub use schema::{Choice, Condition, DialogueFile, Effect, Node};
use std::{error::Error, fmt};
use yuyib_assets::{
    AssetImporter, ImportDiagnostic, ImportDiagnosticSeverity, ImportMatch, ImportProbe,
    ImportSource, ImporterDescriptor, ImporterOutput,
};

/// Maximum source bytes before decoding and after encoding.
pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
/// Maximum lines in one graph.
pub const MAX_NODES: usize = 512;
/// Maximum choices across one graph.
pub const MAX_CHOICES: usize = 4096;
/// Maximum choices on any single line.
pub const MAX_OPTIONS: usize = 32;
/// Maximum entries per condition or effect list.
pub const MAX_RULES: usize = 32;
/// Maximum UTF-8 bytes in a single-line choice caption.
pub const MAX_CHOICE_TEXT_BYTES: usize = 512;
/// Maximum UTF-8 bytes in a multiline node utterance.
pub const MAX_NODE_TEXT_BYTES: usize = 8192;
/// Maximum UTF-8 bytes in a single-line speaker name.
pub const MAX_SPEAKER_BYTES: usize = 256;
/// Explicit media type for hosts with extensionless assets.
pub const MEDIA_TYPE: &str = "application/vnd.yuyib.dialogue+json";

/// File, field or graph validation failure. Array indices start at zero.
#[derive(Debug)]
pub enum DialogueFileError {
    /// Input, output or retained text exceeds the byte limit.
    TooLarge,
    /// Unsupported schema version.
    Version(u32),
    /// Malformed JSON or wrong field type.
    Json(serde_json::Error),
    /// A valid JSON value broke the file contract.
    Invalid {
        /// Node index, when known.
        node: Option<usize>,
        /// Choice index within the node, when known.
        choice: Option<usize>,
        /// Name of the field being checked.
        field: &'static str,
        /// Validation rule.
        reason: &'static str,
    },
    /// Invalid topology or duplicate keys.
    Graph(DialogueDefinitionError),
}

impl fmt::Display for DialogueFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "dialogue exceeds {MAX_SOURCE_BYTES} bytes"),
            Self::Version(v) => write!(f, "unsupported dialogue version {v}"),
            Self::Json(e) => write!(
                f,
                "invalid dialogue JSON at line {}, column {}",
                e.line(),
                e.column()
            ),
            Self::Invalid {
                node,
                choice,
                field,
                reason,
            } => {
                if let Some(i) = node {
                    write!(f, "nodes[{i}].")?;
                }
                if let Some(i) = choice {
                    write!(f, "choices[{i}].")?;
                }
                write!(f, "{field} {reason}")
            }
            Self::Graph(e) => e.fmt(f),
        }
    }
}

impl Error for DialogueFileError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Json(e) => Some(e),
            Self::Graph(e) => Some(e),
            _ => None,
        }
    }
}

impl DialogueFile {
    fn parse(bytes: &[u8]) -> Result<Self, DialogueFileError> {
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(DialogueFileError::TooLarge);
        }
        let schema::Object(file) =
            serde_json::from_slice(bytes).map_err(DialogueFileError::Json)?;
        Ok(file)
    }

    /// Parse and validate an editable asset, preserving node and choice order.
    ///
    /// # Errors
    ///
    /// Rejects oversized input, schema errors and invalid graphs.
    pub fn decode(bytes: &[u8]) -> Result<Self, DialogueFileError> {
        let file = Self::parse(bytes)?;
        file.build()?;
        Ok(file)
    }

    /// Serialize a checked source for a host to save atomically.
    ///
    /// # Errors
    ///
    /// Rejects invalid edits or encoded output above [`MAX_SOURCE_BYTES`].
    pub fn encode(&self) -> Result<Vec<u8>, DialogueFileError> {
        self.build()?;
        let bytes = serde_json::to_vec(self).map_err(DialogueFileError::Json)?;
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(DialogueFileError::TooLarge);
        }
        Ok(bytes)
    }
}

/// Imports a `.ydialogue` file into a graph, leaving session state to the host.
///
/// ```
/// use yuyib_assets::{ImportSource, ImporterRegistry};
/// use yuyib_gameplay::dialogue::json::DialogueJsonImporter;
/// let mut registry = ImporterRegistry::default();
/// registry.register(DialogueJsonImporter)?;
/// let bytes = br#"{"version":1,"id":"panel","start":"a","nodes":[{"id":"a","text":"Ready"}]}"#;
/// let graph = registry.import(ImportSource::new("panel.ydialogue", bytes))?.asset;
/// assert_eq!(graph.start().as_str(), "a");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Default, Debug, Clone, Copy)]
pub struct DialogueJsonImporter;

impl AssetImporter<DialogueGraph> for DialogueJsonImporter {
    type Error = DialogueFileError;
    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor::new("yuyib.dialogue-json", "1.0.0")
            .with_extension("ydialogue")
            .with_media_type(MEDIA_TYPE)
    }
    fn probe(&self, probe: ImportProbe<'_>) -> ImportMatch {
        if probe.media_type == Some(MEDIA_TYPE) {
            ImportMatch::Exact
        } else if probe.extension == Some("ydialogue") {
            ImportMatch::Preferred
        } else {
            ImportMatch::Unsupported
        }
    }
    fn import(
        &self,
        source: ImportSource<'_>,
    ) -> Result<ImporterOutput<DialogueGraph>, Self::Error> {
        let graph = DialogueFile::parse(source.bytes())?.build()?;
        let missing = unreachable_count(&graph);
        let mut output = ImporterOutput::new(graph);
        if missing > 0 {
            output.diagnostics.push(ImportDiagnostic {
                code: "dialogue.unreachable".into(),
                message: format!("{missing} node(s) have no incoming path from the start"),
                severity: ImportDiagnosticSeverity::Warning,
            });
        }
        Ok(output)
    }
}

// Traverse edges regardless of flags. Sessions may revisit a node after a state change.
fn unreachable_count(graph: &DialogueGraph) -> usize {
    let mut pending = vec![graph.start()];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if seen.insert(id)
            && let Some(node) = graph.node(id)
        {
            pending.extend(
                node.choices()
                    .iter()
                    .filter_map(super::DialogueChoice::next),
            );
        }
    }
    graph.nodes.len() - seen.len()
}
