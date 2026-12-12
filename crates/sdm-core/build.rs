//! Packs the shipped search plugins (`plugins/nova3` at the workspace root) into the
//! program, so a fresh PC gets every search site without a separate folder or setup.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            if name != "__pycache__" {
                collect(root, &p, out);
            }
        } else if !(name.contains(".bak-") || name.ends_with(".pyc") || name.ends_with(".zip") || name == "prowlarr.json" || name == "jackett.json") {
            out.push(p);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("..").join("..").join("plugins").join("nova3");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    if files.is_empty() && std::env::var("PROFILE").is_ok_and(|p| p == "release") {
        panic!("no bundled search plugins under {} — a release build would ship with no search sites; is plugins\\nova3 in the tree (and committed)?", root.display());
    }
    let mut code = String::from("pub static BUNDLED_NOVA3: &[(&str, &[u8])] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let abs = f.canonicalize().unwrap().to_string_lossy().replace('\\', "/");
        let abs = abs.trim_start_matches("//?/");
        writeln!(code, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bundled_nova3.rs");
    std::fs::write(out, code).unwrap();
}
