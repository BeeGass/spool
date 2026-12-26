//! `cargo pack`: builds the app and puts it together in `target/app`, where `spool` finds it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pack::{LIMIT, Packed, Sources, Tools, Trouble, build, found, pack};

const HELP: &str = "\
Builds the app of SPOOL for the browser, and puts it together with its styles, fonts and icons.

cargo pack [options]

  --out <folder>          Where the result goes, target/app
  --wasm <program>        The app, if it is compiled already
  --static <folder>       Everything else that belongs to it, crates/app/static
  --wasm-opt <program>    From Binaryen, if it is not on the PATH
  --esbuild <program>     If it is not on the PATH

Without wasm-opt and esbuild the result is too large for the way to a phone, and only for trying out.";

#[derive(Default)]
struct Asked {
    wasm: Option<PathBuf>,
    pages: Option<PathBuf>,
    wasm_opt: Option<PathBuf>,
    esbuild: Option<PathBuf>,
    out: Option<PathBuf>,
}

/// `None` if somebody only wants to read the help.
fn asked() -> Result<Option<Asked>, lexopt::Error> {
    use lexopt::prelude::*;
    let mut asked = Asked::default();
    let mut given = lexopt::Parser::from_env();
    while let Some(next) = given.next()? {
        let place = match next {
            Long("wasm") => &mut asked.wasm,
            Long("static") => &mut asked.pages,
            Long("wasm-opt") => &mut asked.wasm_opt,
            Long("esbuild") => &mut asked.esbuild,
            Long("out") => &mut asked.out,
            Short('h') | Long("help") => return Ok(None),
            other => return Err(other.unexpected()),
        };
        *place = Some(given.value()?.into());
    }
    Ok(Some(asked))
}

fn run(asked: Asked) -> Result<bool, Trouble> {
    // Cargo says where this crate is. Otherwise it is started in the folder of the workspace.
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| ".".into(), |folder| Path::new(&folder).join("../.."));
    let wasm = match asked.wasm {
        Some(wasm) => wasm,
        None => build(&root)?,
    };
    let tools = asked
        .wasm_opt
        .or_else(|| found("wasm-opt"))
        .zip(asked.esbuild.or_else(|| found("esbuild")));
    let pages = asked
        .pages
        .unwrap_or_else(|| root.join("crates/app/static"));
    let is_ours = asked.out.is_none();
    let out = asked.out.unwrap_or_else(|| root.join("target/app"));
    let packed = pack(&Sources {
        wasm: &wasm,
        pages: &pages,
        tools: tools
            .as_ref()
            .map(|(wasm_opt, esbuild)| Tools { wasm_opt, esbuild }),
        out: &out,
        is_ours,
    })?;
    tell(&packed);
    if tools.is_none() {
        println!(
            "wasm-opt and esbuild are not both here, so this is larger than what a phone should load."
        );
    } else if packed.weight > LIMIT {
        eprintln!("That is too much for the first load on the way.");
        return Ok(false);
    }
    Ok(true)
}

fn tell(packed: &Packed) {
    for (name, plain, small) in &packed.files {
        println!("{plain:>9} {small:>9}  {name}");
    }
    println!(
        "{:>19}  of at most {LIMIT}: program, scripts and styles",
        packed.weight
    );
}

fn main() -> ExitCode {
    let asked = match asked() {
        Ok(Some(asked)) => asked,
        Ok(None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("{why}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match run(asked) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
