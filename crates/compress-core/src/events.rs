use serde::{Deserialize, Serialize};
use crate::options::{JpegEncoder, Subsampling};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum JobEvent {
    Queued { files: usize },
    Started { path: PathBuf },
    Stage { path: PathBuf, stage: String },
    Finished { path: PathBuf, output: PathBuf, in_bytes: u64, out_bytes: u64, encoder: String, trace: Vec<(String, u64)>, #[serde(default, skip_serializing_if = "Option::is_none")] undo: Option<crate::undo::Undo>,
        /// Something about the result worth telling the user (e.g. why a PNG got no colour palette).
        #[serde(default, skip_serializing_if = "Option::is_none")] note: Option<String>,
        /// Both encoders' results, when automatic JPEG tried two and this file is the better one.
        #[serde(default, skip_serializing_if = "Option::is_none")] contest: Option<Contest> },
    Skipped { path: PathBuf, reason: String },
    Failed { path: PathBuf, error: String },
    Totals { processed: usize, skipped: usize, failed: usize, in_bytes: u64, out_bytes: u64 },
}

/// What jpegli and MozJPEG each made of one image, jpegli first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contest {
    /// The image is so big that the encoder was chosen on sample tiles: all numbers are then about the tiles.
    pub sampled: bool,
    pub entries: [Entry; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub encoder: JpegEncoder,
    pub kept: bool,
    pub bytes: u64,
    /// SSIMULACRA2, to 0.1.
    pub score: f64,
    /// To 0.01.
    pub butteraugli: f64,
    pub quality: u8,
    pub subsampling: Subsampling,
}
