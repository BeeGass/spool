//! Compiles the app for the browser, the way the phone gets it.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Trouble, at};

const TARGET: &str = "wasm32-unknown-unknown";

/// Every part of a page is then a box with the same few functions, which makes the program much smaller.
const FLAGS: &str = "--cfg erase_components";

/// `root` is the folder with the workspace. The answer is where the program is.
pub fn build(root: &Path) -> Result<PathBuf, Trouble> {
    let cargo = env::var_os("CARGO").map_or_else(|| "cargo".into(), PathBuf::from);
    // A folder of its own, because these flags would make everything else compile again.
    let target = root.join("target/app-program");
    let ended = Command::new(&cargo)
        .current_dir(root)
        .env("RUSTFLAGS", FLAGS)
        .args(["build", "--package", "spool-app", "--profile", "phone"])
        .args(["--target", TARGET, "--target-dir"])
        .arg(&target)
        .status()
        .map_err(at(&cargo))?;
    if !ended.success() {
        return Err(Trouble::Tool { tool: cargo, ended });
    }
    Ok(target.join(TARGET).join("phone/spool_app.wasm"))
}

/// The program with this name on the `PATH`.
pub fn found(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&env::var_os("PATH")?)
        .map(|folder| folder.join(&file))
        .find(|program| program.is_file())
}
