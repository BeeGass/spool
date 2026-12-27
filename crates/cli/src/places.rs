//! Where things are on the different systems.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// What came with the program. Each is looked for next to it, in the ways in which the packages lay it out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The app.
    pub pages: Option<PathBuf>,
    /// The printer's own texts.
    pub texts: Option<PathBuf>,
    /// The program for the live picture.
    pub go2rtc: Option<PathBuf>,
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The folder of whoever started it.
pub fn home() -> Option<PathBuf> {
    env::home_dir()
}

/// Where everything is kept, unless somebody says something else.
pub fn state() -> Option<PathBuf> {
    // systemd has made it already.
    if let Some(folder) = variable("STATE_DIRECTORY") {
        return Some(folder);
    }
    let folder = if cfg!(windows) {
        variable("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else {
        variable("XDG_STATE_HOME").or_else(|| Some(home()?.join(".local/state")))?
    };
    Some(folder.join("spool"))
}

/// For files that nobody needs after a restart.
pub fn run(state: &Path) -> PathBuf {
    variable("RUNTIME_DIRECTORY")
        .or_else(|| Some(variable("XDG_RUNTIME_DIR")?.join("spool")))
        .unwrap_or_else(|| state.join("run"))
}

impl Parts {
    pub fn here() -> Self {
        // A link may lead to it from elsewhere.
        let program = env::current_exe().and_then(|program| program.canonicalize());
        program
            .ok()
            .and_then(|program| Some(Self::around(program.parent()?)))
            .unwrap_or_default()
    }

    /// `folder` is where the program is.
    fn around(folder: &Path) -> Self {
        let above = folder.parent().unwrap_or(folder);
        let go2rtc = format!("go2rtc{}", env::consts::EXE_SUFFIX);
        // Installed on Linux and macOS, unpacked on Windows, and built from the sources.
        let shares = [
            above.join("share/spool"),
            folder.to_owned(),
            above.to_owned(),
        ];
        let first = |name: &str, is_it: fn(&Path) -> bool| {
            let mut places = shares.iter().map(|share| share.join(name));
            places.find(|place| is_it(place))
        };
        Self {
            pages: first("app", |folder| folder.join("index.html").is_file()),
            texts: first("texts.json", Path::is_file),
            go2rtc: [above.join("lib/spool"), folder.to_owned()]
                .map(|folder| folder.join(&go2rtc))
                .into_iter()
                .find(|program| program.is_file()),
        }
    }
}

/// Whether a program can be started: it is at this place, or on the `PATH` if it is only a name.
pub fn is_there(program: &Path) -> bool {
    if program.components().count() > 1 {
        return program.is_file();
    }
    let name = |folder: &Path| {
        let ending = OsStr::new(env::consts::EXE_SUFFIX);
        let mut file = program.as_os_str().to_owned();
        if program.extension().is_none() {
            file.push(ending);
        }
        folder.join(file)
    };
    variable("PATH")
        .is_some_and(|path| env::split_paths(&path).any(|folder| name(&folder).is_file()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn lay_out(files: &[&str]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().expect("a folder");
        for file in files {
            let file = folder.path().join(file);
            fs::create_dir_all(file.parent().expect("a folder")).expect("made");
            fs::write(file, "").expect("written");
        }
        folder
    }

    #[test]
    fn everything_is_found_where_the_packages_put_it() {
        let go2rtc = format!("go2rtc{}", env::consts::EXE_SUFFIX);
        let layouts = [
            ("usr/bin", "usr/share/spool", "usr/lib/spool"),
            ("spool", "spool", "spool"),
        ];
        for (program, share, library) in layouts {
            let files = [
                format!("{share}/app/index.html"),
                format!("{share}/texts.json"),
                format!("{library}/{go2rtc}"),
            ];
            let folder = lay_out(&files.each_ref().map(String::as_str));
            let at = |file: &str| Some(folder.path().join(file));
            let expected = Parts {
                pages: at(&format!("{share}/app")),
                texts: at(&files[1]),
                go2rtc: at(&files[2]),
            };
            let program = folder.path().join(program);
            fs::create_dir_all(&program).expect("made");
            assert_eq!(Parts::around(&program), expected);
        }
    }

    #[test]
    fn what_is_missing_is_not_made_up() {
        let folder = lay_out(&["target/debug/spool"]);
        let parts = Parts::around(&folder.path().join("target/debug"));
        assert_eq!(parts, Parts::default());
    }

    #[test]
    fn a_program_is_a_place_or_a_name() {
        let folder = lay_out(&["here"]);
        assert!(is_there(&folder.path().join("here")));
        assert!(!is_there(&folder.path().join("there")));
        assert!(!is_there(Path::new("a-program-that-nobody-has")));
        assert!(is_there(Path::new(if cfg!(windows) {
            "cmd"
        } else {
            "sh"
        })));
    }
}
