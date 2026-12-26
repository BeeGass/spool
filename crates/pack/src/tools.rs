//! The two programs that make small what the phone has to load.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::{Trouble, at, read};

/// What browsers since 2023 understand, and what `rustc` uses.
const FEATURES: [&str; 7] = [
    "--enable-bulk-memory",
    "--enable-bulk-memory-opt",
    "--enable-multivalue",
    "--enable-mutable-globals",
    "--enable-nontrapping-float-to-int",
    "--enable-reference-types",
    "--enable-sign-ext",
];

/// Of the many ways that were tried, this one makes the smallest file once it is packed. A function that is
/// used only once is not put into the one that uses it: on their own both look more like others, which saves a
/// tenth. And nothing is kept for programs that use the first 1024 bytes of the memory, which are the far end
/// of the stack here.
const SMALL: [&str; 4] = [
    "-Oz",
    "--one-caller-inline-max-function-size",
    "0",
    "--low-memory-unused",
];

pub struct Tools<'a> {
    pub wasm_opt: &'a Path,
    pub esbuild: &'a Path,
}

/// Runs a program and takes what it writes.
fn ask(tool: &Path, words: &[&OsStr]) -> Result<Vec<u8>, Trouble> {
    let mut command = Command::new(tool);
    let answer = command.args(words).stderr(Stdio::inherit()).output();
    let answer = answer.map_err(at(tool))?;
    if answer.status.success() {
        Ok(answer.stdout)
    } else {
        Err(Trouble::Tool {
            tool: tool.to_owned(),
            ended: answer.status,
        })
    }
}

impl Tools<'_> {
    pub fn program(&self, program: &[u8]) -> Result<Vec<u8>, Trouble> {
        let work = tempfile::tempdir().map_err(Trouble::Work)?;
        let (large, small) = (
            work.path().join("large.wasm"),
            work.path().join("small.wasm"),
        );
        fs::write(&large, program).map_err(at(&large))?;
        let mut words: Vec<&OsStr> = SMALL.iter().chain(&FEATURES).map(OsStr::new).collect();
        words.extend([large.as_os_str(), "-o".as_ref(), small.as_os_str()]);
        ask(self.wasm_opt, &words)?;
        read(&small)
    }

    /// The script that starts the program, without what nobody asks it for. A library brings along whole
    /// classes that the console has no use for. They stay only because of the lines that are changed here:
    /// one registers a class for a new way to give it back, the other could do anything as far as a tool sees.
    pub fn loader(&self, script: &str) -> Result<String, Trouble> {
        let work = tempfile::tempdir().map_err(Trouble::Work)?;
        let (bound, app) = (work.path().join("bound.js"), work.path().join("app.js"));
        let lines = script.lines();
        let lines = lines.filter(|line| !line.starts_with("if (Symbol.dispose) "));
        let script = lines.collect::<Vec<_>>().join("\n").replace(
            ": new FinalizationRegistry(",
            ": /* @__PURE__ */ new FinalizationRegistry(",
        );
        fs::write(&bound, script).map_err(at(&bound))?;
        fs::write(&app, r#"export { default } from "./bound.js";"#).map_err(at(&app))?;
        self.shrink(&app, &["--bundle", "--format=esm"])
    }

    /// A script or the styles.
    pub fn text(&self, file: &Path) -> Result<String, Trouble> {
        let is_script = file.extension().is_some_and(|kind| kind == "js");
        self.shrink(file, if is_script { &["--format=esm"] } else { &[] })
    }

    fn shrink(&self, file: &Path, how: &[&str]) -> Result<String, Trouble> {
        let mut words = vec![file.as_os_str()];
        words.extend(["--minify", "--charset=utf8", "--log-level=warning"].map(OsStr::new));
        words.extend(how.iter().map(OsStr::new));
        let small = ask(self.esbuild, &words)?;
        String::from_utf8(small).map_err(|_| Trouble::NoText(file.to_owned()))
    }
}
