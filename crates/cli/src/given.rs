//! What was set on the command line, as `--port 8092`, or in the settings file, as `port = 8092`. Both have
//! the same names, and the command line wins.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use lexopt::Arg;
use spool_core::conf;

use crate::Error;
use crate::places;

/// Those without a value.
const SWITCHES: [&str; 3] = ["open", "samples", "unguarded"];

/// One thing that somebody has set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub name: String,
    value: OsString,
}

/// What the program is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Help,
    Version,
    /// The command, if there is one, and everything that was set, in the order in which it counts.
    Run(Option<String>, Vec<Given>),
}

impl Given {
    pub fn text(self) -> Result<String, Error> {
        self.value.into_string().map_err(|value| Error::Value {
            name: self.name,
            value: value.to_string_lossy().into_owned(),
            why: "it is not a text".to_owned(),
        })
    }

    pub fn parsed<T: FromStr>(self) -> Result<T, Error>
    where
        T::Err: ToString,
    {
        let name = self.name.clone();
        let value = self.text()?;
        value.parse().map_err(|why: T::Err| Error::Value {
            name,
            value,
            why: why.to_string(),
        })
    }

    pub fn path(self) -> PathBuf {
        self.value.into()
    }
}

/// Reads the command line, and before that the file: the one that `--config` names, or else `spool.conf` in the
/// folder where everything is kept.
pub fn read(words: impl IntoIterator<Item = OsString>) -> Result<Asked, Error> {
    let mut command = None;
    let mut line = Vec::new();
    let mut named = None;
    let mut words = lexopt::Parser::from_iter(words);
    while let Some(word) = words.next()? {
        let name = match word {
            Arg::Long("help") | Arg::Short('h') => return Ok(Asked::Help),
            Arg::Long("version") | Arg::Short('V') => return Ok(Asked::Version),
            Arg::Long(name) => name.to_owned(),
            Arg::Value(word) if command.is_none() => {
                command = Some(word.to_string_lossy().into_owned());
                continue;
            }
            other => return Err(other.unexpected().into()),
        };
        let value = if SWITCHES.contains(&name.as_str()) {
            OsString::new()
        } else {
            words.value()?
        };
        if name == "config" {
            named = Some(PathBuf::from(value));
        } else {
            line.push(Given { name, value });
        }
    }
    // An example has nothing that lasts, so only the service looks there by itself.
    let file = match named {
        None if command.is_none() => usual_file(&line),
        named => named,
    };
    let mut given = file.map_or_else(|| Ok(Vec::new()), |file| in_file(&file))?;
    given.append(&mut line);
    Ok(Asked::Run(command, given))
}

fn usual_file(line: &[Given]) -> Option<PathBuf> {
    let told = line.iter().rfind(|given| given.name == "state");
    let folder = told.map_or_else(places::state, |given| Some(PathBuf::from(&given.value)))?;
    Some(folder.join("spool.conf")).filter(|file| file.is_file())
}

fn in_file(file: &Path) -> Result<Vec<Given>, Error> {
    let text = fs::read_to_string(file).map_err(|error| Error::File {
        file: file.to_owned(),
        error,
    })?;
    let settings = conf::read(&text).map_err(|line| Error::Line {
        file: file.to_owned(),
        line,
    })?;
    let mut given = Vec::new();
    for (name, value) in settings {
        if SWITCHES.contains(&name) {
            return Err(Error::Switch {
                file: file.to_owned(),
                name: name.to_owned(),
            });
        }
        let value = match value.strip_prefix("~/") {
            // On the command line the shell does it.
            Some(rest) => {
                places::home().map_or_else(|| value.into(), |home| home.join(rest).into())
            }
            None => value.into(),
        };
        let name = name.to_owned();
        given.push(Given { name, value });
    }
    Ok(given)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(name: &str, value: &str) -> Given {
        Given {
            name: name.into(),
            value: value.into(),
        }
    }

    fn asked(line: &str) -> Result<Asked, Error> {
        read(
            ["spool"]
                .into_iter()
                .chain(line.split_whitespace())
                .map(Into::into),
        )
    }

    #[test]
    fn the_command_line_counts_last() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("spool.conf");
        fs::write(
            &file,
            "# where it listens\nport = 8000\nowner = \"you@example.com\"\n",
        )
        .expect("written");
        let line = format!("try --port 9000 --config {} --open", file.display());
        let expected = Asked::Run(
            Some("try".into()),
            vec![
                given("port", "8000"),
                given("owner", "you@example.com"),
                given("port", "9000"),
                given("open", ""),
            ],
        );
        assert_eq!(asked(&line).expect("it makes sense"), expected);
    }

    #[test]
    fn a_line_that_makes_no_sense_is_named() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("spool.conf");
        for (text, expected) in [
            ("port = 1\n\nport 2\n", "spool.conf, line 3: "),
            ("open = no\n", "spool.conf: `open` "),
        ] {
            fs::write(&file, text).expect("written");
            let said = in_file(&file).expect_err("no sense").to_string();
            assert!(said.contains(expected), "{said}");
        }
    }

    /// The start menu and Homebrew start it without any words.
    #[test]
    fn the_file_in_the_usual_folder_does_not_have_to_be_named() {
        let folder = tempfile::tempdir().expect("a folder");
        let state = folder.path().display();
        let line = [given("state", &state.to_string())];
        let without = asked(&format!("--state {state}")).expect("nothing is there");
        assert_eq!(without, Asked::Run(None, line.to_vec()));

        fs::write(folder.path().join("spool.conf"), "port = 8000\n").expect("written");
        let with = asked(&format!("--state {state}")).expect("it makes sense");
        let expected = [&[given("port", "8000")], &line[..]].concat();
        assert_eq!(with, Asked::Run(None, expected));

        let other = folder.path().join("other.conf");
        fs::write(&other, "port = 9000\n").expect("written");
        let named = asked(&format!("--config {} --state {state}", other.display()));
        let expected = [&[given("port", "9000")], &line[..]].concat();
        assert_eq!(named.expect("it makes sense"), Asked::Run(None, expected));

        let example = asked(&format!("try --state {state}")).expect("it makes sense");
        assert_eq!(example, Asked::Run(Some("try".into()), line.to_vec()));
    }

    #[test]
    fn help_and_version_need_nothing_else() {
        assert_eq!(asked("--port 1 --help").expect("help"), Asked::Help);
        assert_eq!(asked("-V").expect("the version"), Asked::Version);
        assert!(asked("one two").is_err());
        assert!(asked("--port").is_err());
    }

    #[test]
    fn a_value_that_does_not_fit_is_named() {
        let wrong = given("port", "many").parsed::<u16>();
        let said = wrong.expect_err("not a number").to_string();
        assert!(said.starts_with("--port many: "), "{said}");
    }
}
