//! Helpers shared by the unit tests.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::log::profile::{CompiledProfile, LogProfile, compile_profile};

/// Compiles a multiline test profile with `pattern`.
pub fn compiled(pattern: &str) -> CompiledProfile {
    compile_profile(&LogProfile::new("test", pattern)).unwrap()
}

/// Path of a test file in the system temp folder.
pub fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("logviewer_test_{name}"))
}

/// Appends `bytes` to an existing file.
pub fn append(path: &Path, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(bytes).unwrap();
}
