//! Gives everything in this crate one number. The app and the service talk to each other in a form that does
//! not say what it holds, so each of them has to know that the other was built from the same sources.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::{fs, io};

fn main() -> io::Result<()> {
    let mut files = Vec::new();
    collect(Path::new("src"), &mut files)?;
    files.sort();
    let mut sum = DefaultHasher::new();
    for file in files {
        file.hash(&mut sum);
        fs::read(&file)?.hash(&mut sum);
    }
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rustc-env=PRINTER_CORE={:016x}", sum.finish());
    Ok(())
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}
