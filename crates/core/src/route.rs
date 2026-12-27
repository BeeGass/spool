//! The addresses of the app's pages. One address belongs to one thing, not to one layout: a file is a page
//! of its own on the folded phone, and the right half next to the list on the unfolded one.

use crate::view::{FileId, Side, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Print,
    Files,
    Filament,
    Control,
    Log,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum Route {
    #[default]
    Print,
    Picture,
    Parts,
    Files,
    File(FileId),
    Spools(FileId),
    AddFile,
    Timelapses,
    Timelapse(String),
    Filament,
    Spool(Source),
    Loading,
    Drying,
    Heat,
    Air,
    Move,
    Log,
    Stopped,
    Settings,
    FirstStart,
}

impl Tab {
    pub const ALL: [Self; 5] = [
        Self::Print,
        Self::Files,
        Self::Filament,
        Self::Control,
        Self::Log,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Print => "Print",
            Self::Files => "Files",
            Self::Filament => "Filament",
            Self::Control => "Control",
            Self::Log => "Log",
        }
    }

    pub fn first_page(self) -> Route {
        match self {
            Self::Print => Route::Print,
            Self::Files => Route::Files,
            Self::Filament => Route::Filament,
            Self::Control => Route::Heat,
            Self::Log => Route::Log,
        }
    }
}

impl Route {
    pub fn parse(address: &str) -> Option<Self> {
        let path = address.split(['?', '#']).next().unwrap_or("");
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        Some(match parts.as_slice() {
            [] => Self::Print,
            ["print", "picture"] => Self::Picture,
            ["print", "parts"] => Self::Parts,
            ["files"] => Self::Files,
            ["files", "add"] => Self::AddFile,
            ["files", "timelapses"] => Self::Timelapses,
            ["files", "timelapses", name] => Self::Timelapse(decode(name)?),
            ["files", id] => Self::File(file_id(id)?),
            ["files", id, "spools"] => Self::Spools(file_id(id)?),
            ["filament"] => Self::Filament,
            ["filament", "loading"] => Self::Loading,
            ["filament", "drying"] => Self::Drying,
            ["filament", "slot", slot] => Self::Spool(Source::Slot(
                slot.parse().ok().filter(|n| (1..=4).contains(n))?,
            )),
            ["filament", "outside", "left"] => Self::Spool(Source::Outside(Side::Left)),
            ["filament", "outside", "right"] => Self::Spool(Source::Outside(Side::Right)),
            ["control"] => Self::Heat,
            ["control", "air"] => Self::Air,
            ["control", "move"] => Self::Move,
            ["log"] => Self::Log,
            ["log", "stopped"] => Self::Stopped,
            ["log", "settings"] => Self::Settings,
            ["first-start"] => Self::FirstStart,
            _ => return None,
        })
    }

    pub fn path(&self) -> String {
        match self {
            Self::Print => "/".to_owned(),
            Self::Picture => "/print/picture".to_owned(),
            Self::Parts => "/print/parts".to_owned(),
            Self::Files => "/files".to_owned(),
            Self::File(id) => format!("/files/{}", id.0),
            Self::Spools(id) => format!("/files/{}/spools", id.0),
            Self::AddFile => "/files/add".to_owned(),
            Self::Timelapses => "/files/timelapses".to_owned(),
            Self::Timelapse(name) => format!("/files/timelapses/{}", encode(name)),
            Self::Filament => "/filament".to_owned(),
            Self::Spool(Source::Slot(slot)) => format!("/filament/slot/{slot}"),
            Self::Spool(Source::Outside(side)) => format!("/filament/outside/{}", side.name()),
            Self::Loading => "/filament/loading".to_owned(),
            Self::Drying => "/filament/drying".to_owned(),
            Self::Heat => "/control".to_owned(),
            Self::Air => "/control/air".to_owned(),
            Self::Move => "/control/move".to_owned(),
            Self::Log => "/log".to_owned(),
            Self::Stopped => "/log/stopped".to_owned(),
            Self::Settings => "/log/settings".to_owned(),
            Self::FirstStart => "/first-start".to_owned(),
        }
    }

    pub fn tab(&self) -> Tab {
        match self {
            Self::Print | Self::Picture | Self::Parts => Tab::Print,
            Self::Files
            | Self::File(_)
            | Self::Spools(_)
            | Self::AddFile
            | Self::Timelapses
            | Self::Timelapse(_) => Tab::Files,
            Self::Filament | Self::Spool(_) | Self::Loading | Self::Drying => Tab::Filament,
            Self::Heat | Self::Air | Self::Move => Tab::Control,
            Self::Log | Self::Stopped | Self::Settings | Self::FirstStart => Tab::Log,
        }
    }

    /// Where the back arrow leads. `None` for the pages that a tab opens.
    pub fn parent(&self) -> Option<Self> {
        Some(match self {
            Self::Print
            | Self::Files
            | Self::Timelapses
            | Self::Filament
            | Self::Heat
            | Self::Air
            | Self::Move
            | Self::Log => return None,
            Self::Picture | Self::Parts => Self::Print,
            Self::File(_) | Self::AddFile => Self::Files,
            Self::Spools(id) => Self::File(id.clone()),
            Self::Timelapse(_) => Self::Timelapses,
            Self::Spool(_) | Self::Loading | Self::Drying => Self::Filament,
            Self::Stopped | Self::Settings => Self::Log,
            Self::FirstStart => Self::Settings,
        })
    }
}

fn file_id(text: &str) -> Option<FileId> {
    let fits = !text.is_empty()
        && text.len() <= 40
        && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    fits.then(|| FileId(text.to_owned()))
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let digits = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(digits, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_address_leads_back_to_its_page() {
        let id = FileId("9f2c61ab03d4e5f6-1".into());
        for route in [
            Route::Print,
            Route::Picture,
            Route::Parts,
            Route::Files,
            Route::File(id.clone()),
            Route::Spools(id),
            Route::AddFile,
            Route::Timelapses,
            Route::Timelapse("globe trophy/ä?.mp4".into()),
            Route::Filament,
            Route::Spool(Source::Slot(3)),
            Route::Spool(Source::Outside(Side::Left)),
            Route::Spool(Source::Outside(Side::Right)),
            Route::Loading,
            Route::Drying,
            Route::Heat,
            Route::Air,
            Route::Move,
            Route::Log,
            Route::Stopped,
            Route::Settings,
            Route::FirstStart,
        ] {
            assert_eq!(
                Route::parse(&route.path()),
                Some(route.clone()),
                "{}",
                route.path()
            );
            let mut at = route;
            for _ in 0..4 {
                match at.parent() {
                    Some(parent) => at = parent,
                    None => break,
                }
            }
            assert_eq!(at.parent(), None, "the back arrow ends at a page of a tab");
        }
    }

    #[test]
    fn an_address_that_does_not_exist_is_none() {
        for wrong in [
            "/x",
            "/filament/slot/5",
            "/filament/slot/x",
            "/files/<script>",
            "/files/%zz/x/y",
        ] {
            assert_eq!(Route::parse(wrong), None, "{wrong}");
        }
        assert_eq!(Route::parse("/?shared=1"), Some(Route::Print));
    }
}
