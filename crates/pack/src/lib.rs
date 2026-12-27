//! Puts the pages together: the program for the browser, the script that starts it,
//! styles, fonts and icons.
//!
//! Every file under `/a/` gets a digest of its content into its name, so a phone can keep it for good: when
//! the content changes, so does the name. In the sources the names stand without the digest.

mod build;
mod names;
mod order;
mod tools;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use brotli::enc::BrotliEncoderParams;
use sha2::{Digest, Sha256};
use wasm_bindgen_cli_support::{Bindgen, Output};

pub use build::{build, found};
pub use tools::Tools;

/// Bytes that the program, its scripts and the styles may have altogether when they are packed.
pub const LIMIT: usize = 300_000;

/// Letters of the digest in a name.
const DIGEST: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("{}: {why}", path.display())]
    File { path: PathBuf, why: io::Error },
    #[error("{} is not a text", .0.display())]
    NoText(PathBuf),
    #[error("the program cannot be bound to the browser: {0}")]
    Bind(String),
    #[error("the program needs scripts of its own, which are not packed: {0}")]
    Scripts(String),
    #[error(transparent)]
    Names(#[from] names::Missing),
    #[error("the functions of the program cannot be sorted: {0}")]
    Order(String),
    #[error("there is no place to work in: {0}")]
    Work(io::Error),
    #[error("{} ended with {ended}", tool.display())]
    Tool { tool: PathBuf, ended: ExitStatus },
    #[error("{file} names /a/{name}, and there is no such file")]
    Unknown { file: String, name: String },
    #[error("{} holds something else than an earlier result", .0.display())]
    NotOurs(PathBuf),
}

pub struct Sources<'a> {
    /// The program as `cargo` has made it.
    pub wasm: &'a Path,
    /// The folder with everything else.
    pub pages: &'a Path,
    /// They make everything small. Without them the result is only for trying out.
    pub tools: Option<Tools<'a>>,
    pub out: &'a Path,
    /// Nobody else puts anything into `out`, so everything in it can go. A build cache may bring back only a
    /// part of an earlier result, which cannot be recognised any more.
    pub is_ours: bool,
}

/// What came out: names and sizes, plain and packed.
#[derive(Debug, Default)]
pub struct Packed {
    pub files: Vec<(String, usize, usize)>,
    /// Bytes that count towards the limit.
    pub weight: usize,
}

/// The files of the result. The name in the sources leads to the one with the digest.
#[derive(Default)]
struct Files {
    names: BTreeMap<String, String>,
    contents: BTreeMap<String, Vec<u8>>,
}

fn digest(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    let letters: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    letters[..DIGEST].to_owned()
}

impl Files {
    fn add(&mut self, name: &str, content: Vec<u8>) {
        let digest = digest(&content);
        let hashed = match name.rsplit_once('.') {
            Some((stem, kind)) => format!("{stem}.{digest}.{kind}"),
            None => format!("{name}.{digest}"),
        };
        self.contents.insert(format!("a/{hashed}"), content);
        self.names.insert(name.to_owned(), hashed);
    }

    /// Puts the digests into every `/a/…` of a text.
    fn fill_in(&self, file: &str, text: &str) -> Result<String, Trouble> {
        const BEFORE: &str = "/a/";
        let mut filled = String::with_capacity(text.len() + 256);
        let mut rest = text;
        while let Some(at) = rest.find(BEFORE) {
            let (before, after) = rest.split_at(at + BEFORE.len());
            filled += before;
            let end = after
                .find(|letter: char| !(letter.is_ascii_alphanumeric() || "._-".contains(letter)))
                .unwrap_or(after.len());
            let (name, then) = after.split_at(end);
            // `/a/*` stands for all of them.
            if !name.is_empty() {
                let hashed = self.names.get(name).ok_or_else(|| Trouble::Unknown {
                    file: file.to_owned(),
                    name: name.to_owned(),
                })?;
                filled += hashed;
            }
            rest = then;
        }
        filled += rest;
        Ok(filled)
    }
}

/// The two constants that `sw.js` begins with: a name that is new with every version, and what belongs to it.
fn constants(names: &[&str], version: &str) -> String {
    let files: Vec<String> = names
        .iter()
        .map(|name| serde_json::Value::from(*name).to_string())
        .collect();
    format!(
        "const NAME = \"pages-{version}\";\nconst FILES = [{}];\n",
        files.join(", ")
    )
}

/// Says at which path something went wrong.
fn at(path: &Path) -> impl Fn(io::Error) -> Trouble {
    |why| Trouble::File {
        path: path.to_owned(),
        why,
    }
}

fn read(path: &Path) -> Result<Vec<u8>, Trouble> {
    fs::read(path).map_err(at(path))
}

fn read_text(path: &Path) -> Result<String, Trouble> {
    String::from_utf8(read(path)?).map_err(|_| Trouble::NoText(path.to_owned()))
}

/// The files of a folder in the order of their names. The licences of the fonts stay with the sources.
fn list(folder: &Path) -> Result<Vec<PathBuf>, Trouble> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(at(folder))? {
        let path = entry.map_err(at(folder))?.path();
        if path.extension().is_some_and(|kind| kind != "txt") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().map(OsStr::to_string_lossy);
    name.map(String::from).unwrap_or_default()
}

/// The script that loads the program, and the program itself. Both are as small as they can be, if there are
/// tools for that.
fn bind(wasm: &Path, tools: Option<&Tools<'_>>) -> Result<(String, Vec<u8>), Trouble> {
    let trouble = |why| Trouble::Bind(format!("{why:#}"));
    let mut bound = Bindgen::new()
        .input_path(wasm)
        .out_name("app")
        .web(true)
        .map_err(trouble)?
        .typescript(false)
        // `start.js` says where the program is.
        .omit_default_module_path(true)
        .remove_name_section(true)
        .remove_producers_section(true)
        .generate_output()
        .map_err(trouble)?;
    speaks_for_itself(&bound)?;
    let script = bound.js().to_owned();
    let program = bound.wasm_mut();
    let script = names::shorten(&script, program)?;
    let Some(tools) = tools else {
        return Ok((script, program.emit_wasm()));
    };
    let script = tools.loader(&script)?;
    names::drop_unused(&script, program);
    let program = tools.program(&program.emit_wasm())?;
    let program = order::sort(&program);
    Ok((
        script,
        program.map_err(|why| Trouble::Order(why.to_string()))?,
    ))
}

/// Scripts that a library brings along would be missing in the result.
fn speaks_for_itself(bound: &Output) -> Result<(), Trouble> {
    // Every library that speaks to the browser is named here, most of them with nothing.
    let inline = bound.snippets().iter();
    let inline = inline.filter_map(|(name, scripts)| (!scripts.is_empty()).then_some(name));
    match inline.chain(bound.local_modules().keys()).next() {
        Some(script) => Err(Trouble::Scripts(script.clone())),
        None => Ok(()),
    }
}

fn compress(content: &[u8], quality: i32) -> Vec<u8> {
    let how = BrotliEncoderParams {
        quality,
        size_hint: content.len(),
        ..BrotliEncoderParams::default()
    };
    let mut packed = Vec::new();
    // Reading from memory and writing to memory cannot fail.
    brotli::BrotliCompress(&mut &*content, &mut packed, &how).expect("memory takes everything");
    packed
}

/// Fonts and pictures are packed already.
fn can_be_packed(name: &str) -> bool {
    !(name.ends_with(".woff2") || name.ends_with(".png"))
}

/// What the phone has to load before the first page is there.
fn has_weight(name: &str) -> bool {
    [".wasm", ".js", ".css", ".html"]
        .iter()
        .any(|kind| name.ends_with(kind))
        && name != "sw.js"
}

/// Removes an earlier result, and nothing else if the folder is somebody's.
fn make_room(out: &Path, is_ours: bool) -> Result<(), Trouble> {
    if !out.exists() {
        return Ok(());
    }
    let earlier = out.join("a").is_dir() && out.join("sw.js").is_file();
    let empty = fs::read_dir(out).map_err(at(out))?.next().is_none();
    if !is_ours && !earlier && !empty {
        return Err(Trouble::NotOurs(out.to_owned()));
    }
    fs::remove_dir_all(out).map_err(at(out))
}

/// Makes the folder that the service hands out.
pub fn pack(from: &Sources<'_>) -> Result<Packed, Trouble> {
    let mut files = Files::default();
    for folder in ["fonts", "icons"] {
        for path in list(&from.pages.join(folder))? {
            files.add(&name_of(&path), read(&path)?);
        }
    }
    let page = |name: &str| read_text(&from.pages.join(name));
    let tools = from.tools.as_ref();
    let small = |name: &str| match tools {
        Some(tools) => tools.text(&from.pages.join(name)),
        None => page(name),
    };

    // Each of these may name only what came before it.
    let (script, program) = bind(from.wasm, tools)?;
    files.add("app.wasm", program);
    files.add("app.js", script.into_bytes());
    for name in ["styles.css", "phone.js", "look.js", "start.js"] {
        let text = files.fill_in(name, &small(name)?)?;
        files.add(name, text.into_bytes());
    }
    for name in ["index.html", "app.webmanifest"] {
        let text = files.fill_in(name, &page(name)?)?;
        files.contents.insert(name.to_owned(), text.into_bytes());
    }

    let worker = page("sw.js")?;
    let mut everything = Sha256::new();
    everything.update(&worker);
    for (name, content) in &files.contents {
        everything.update(name);
        everything.update(Sha256::digest(content));
    }
    let version = digest(&everything.finalize());
    let addresses: Vec<String> = files
        .contents
        .keys()
        .map(|name| match name.as_str() {
            "index.html" => "/".to_owned(),
            name => format!("/{name}"),
        })
        .collect();
    let names: Vec<&str> = addresses.iter().map(String::as_str).collect();
    let worker = constants(&names, &version) + &worker;
    files
        .contents
        .insert("sw.js".to_owned(), worker.into_bytes());

    write(from, &files)
}

fn write(from: &Sources<'_>, files: &Files) -> Result<Packed, Trouble> {
    make_room(from.out, from.is_ours)?;
    let folder = from.out.join("a");
    fs::create_dir_all(&folder).map_err(at(&folder))?;
    let keep = |path: PathBuf, content: &[u8]| fs::write(&path, content).map_err(at(&path));
    // The last few bytes cost most of the time, and matter only for the real thing.
    let quality = if from.tools.is_some() { 11 } else { 5 };
    let mut packed = Packed::default();
    for (name, content) in &files.contents {
        keep(from.out.join(name), content)?;
        let mut small = content.len();
        if can_be_packed(name) {
            let content = compress(content, quality);
            small = content.len();
            keep(from.out.join(format!("{name}.br")), &content)?;
        }
        if has_weight(name) {
            packed.weight += small;
        }
        packed.files.push((name.clone(), content.len(), small));
    }
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_changes_with_the_content() {
        let mut files = Files::default();
        files.add("styles.css", b"a{}".to_vec());
        let before = files.names["styles.css"].clone();
        assert!(before.starts_with("styles.") && before.ends_with(".css"));
        files.add("styles.css", b"b{}".to_vec());
        assert_ne!(files.names["styles.css"], before);
    }

    #[test]
    fn the_digest_is_put_into_every_reference() -> Result<(), Trouble> {
        let mut files = Files::default();
        files.add("inter-400.woff2", b"font".to_vec());
        let hashed = files.names["inter-400.woff2"].clone();
        let filled = files.fill_in("styles.css", r#"url("/a/inter-400.woff2") "/a/*""#)?;
        assert_eq!(filled, format!(r#"url("/a/{hashed}") "/a/*""#));
        Ok(())
    }

    #[test]
    fn a_name_that_nothing_has_is_a_mistake() {
        let files = Files::default();
        let trouble = files.fill_in("index.html", r#"<img src="/a/logo.png">"#);
        assert!(matches!(trouble, Err(Trouble::Unknown { name, .. }) if name == "logo.png"));
    }

    #[test]
    fn the_worker_knows_what_belongs_to_its_version() {
        let begins = constants(&["/", "/a/app.12.js"], "34ab");
        assert_eq!(
            begins,
            "const NAME = \"pages-34ab\";\nconst FILES = [\"/\", \"/a/app.12.js\"];\n"
        );
    }

    #[test]
    fn packing_loses_nothing() {
        let content = b"the same thing again and again and again ".repeat(50);
        let packed = compress(&content, 11);
        assert!(packed.len() < content.len() / 10);
        let mut again = Vec::new();
        brotli::BrotliDecompress(&mut packed.as_slice(), &mut again).expect("it was just packed");
        assert_eq!(again, content);
    }

    #[test]
    fn only_a_folder_of_its_own_is_emptied_whatever_is_in_it() -> io::Result<()> {
        let place = tempfile::tempdir()?;
        let out = place.path().join("app");
        fs::create_dir_all(out.join("a"))?;
        fs::write(out.join("letter.txt"), "Dear Sir")?;
        assert!(matches!(make_room(&out, false), Err(Trouble::NotOurs(_))));
        assert!(out.join("letter.txt").exists());
        // The rest of an earlier result, as a build cache can bring it back.
        assert!(make_room(&out, true).is_ok() && !out.exists());
        Ok(())
    }
}
