//! Where the installer build finds the release programs it packs. Used by
//! `build.rs` and by the installer's tests.

use std::path::{Path, PathBuf};

/// The folder that holds the release programs, for a build script's `OUT_DIR`.
///
/// Cargo has put build-script output at `<profile>/build/<pkg>-<hash>/out` and,
/// in newer versions, at `<profile>/build/<pkg>/<hash>/out`. Either way the
/// programs sit in the profile folder, the parent of the nearest `build` folder
/// above `out` (for a cross build that is `<target>/<triple>/<profile>`). Only
/// that folder counts: a farther folder named `build`, or another profile or
/// target, could hold stale or foreign programs. When the build folder lives
/// apart from the programs, set `SDM_PAYLOAD_DIR`.
pub fn release_dir(out_dir: &Path) -> PathBuf {
    out_dir
        .ancestors()
        .skip(1)
        .find(|a| {
            a.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("build"))
        })
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// A payload file worth packing: it exists and is not empty.
pub fn usable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}
