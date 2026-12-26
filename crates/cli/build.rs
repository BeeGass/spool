//! Gives the program for Windows its icon, and its name in the list of what runs.

use std::{env, io};

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=spool.ico");
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("spool.ico")
            .set("ProductName", "SPOOL")
            .set("FileDescription", "SPOOL")
            .set("LegalCopyright", "Copyright (c) 2026 Bryan Gass")
            .compile()?;
    }
    Ok(())
}
