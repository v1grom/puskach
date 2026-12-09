//! File hashing for cache staleness detection.
//!
//! Computes SHA-256 of deployed executables. The hash is stored on the SMB
//! share as `hash.txt` alongside each version directory, and copied into the
//! local cache during [`prefetch`](crate::delivery::prefetch_version).
//! On launch, the hashes are compared to detect stale cache entries.

use crate::error::Result;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Compute the SHA-256 hex digest of a file.
///
/// Reads the file in 8 KiB chunks to keep memory usage low.
pub fn file_hash(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let result = hasher.finalize();
    let hex: String = result.iter().map(|b| format!("{b:02x}")).collect();
    Ok(hex)
}
