//! The settings files of the service and of the guard: a line for each setting, such as `port = 8092`.

/// The settings in such a text, in their order, or the number of the first line that makes no sense. A line
/// that begins with `#` is a comment, and a value may stand in quotes.
pub fn read(text: &str) -> Result<Vec<(&str, &str)>, usize> {
    let mut all = Vec::new();
    for (line, number) in text.lines().map(str::trim).zip(1..) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once('=').ok_or(number)?;
        let (name, value) = (name.trim(), unquoted(value.trim()));
        if name.is_empty() || value.is_empty() {
            return Err(number);
        }
        all.push((name, value));
    }
    Ok(all)
}

fn unquoted(value: &str) -> &str {
    let inside = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'));
    inside.unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_a_line_with_a_name_and_a_value() {
        let text = "# where it listens\n\nport = 8000\n  owner=\"you@example.com\"\n";
        let expected = [("port", "8000"), ("owner", "you@example.com")];
        assert_eq!(read(text).unwrap(), expected);
        // Only the first sign counts, and a comment has a line of its own.
        let hidden = "ntfy = https://ntfy.sh/a#b=c";
        assert_eq!(read(hidden).unwrap(), [("ntfy", "https://ntfy.sh/a#b=c")]);
    }

    #[test]
    fn a_line_that_makes_no_sense_is_named() {
        assert_eq!(read("port = 1\n\nport 2"), Err(3));
        assert_eq!(read("= 1"), Err(1));
        assert_eq!(read("port ="), Err(1));
        assert_eq!(read("port = \"\""), Err(1));
    }
}
