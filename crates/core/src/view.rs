//! What the service sends to the app, and what the app may ask for.
//!
//! A value that the printer has not reported is `None`, and the app shows a dash. It is never filled with
//! a guess.

use serde::{Deserialize, Serialize};

use crate::first::Reach;
use crate::guard::Guard;
use crate::locks::Why;
use crate::time::Timestamp;
use crate::tint::Rgb;

pub type Minutes = u32;

/// Everything the app shows. Built after every report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    /// When it was built.
    pub at: Timestamp,
    /// The printer's last message.
    pub heard: Option<Timestamp>,
    pub reach: Reach,
    pub screen: Screen,
    pub job: Option<Job>,
    /// The print before, once its page is gone.
    pub last: Option<Last>,
    pub heat: Heat,
    /// When heat that was set by hand goes off by itself.
    pub heat_ends: Option<Timestamp>,
    pub air: Air,
    pub light: Option<bool>,
    pub speed: Option<Speed>,
    pub nozzles: Sides<Nozzle>,
    pub ams: Option<Ams>,
    pub outside: Sides<Option<Spool>>,
    pub loading: Option<Loading>,
    pub door_open: Option<bool>,
    pub cover_open: Option<bool>,
    pub stick: Stick,
    /// When the owner marked it. Empty again with every start.
    pub bed_clear: Option<Timestamp>,
    pub wishes: Vec<Wish>,
    /// Pressed keys that wait or have failed.
    pub doing: Vec<Doing>,
    pub guard: Guard,
    /// When the last single picture was taken.
    pub still: Option<Timestamp>,
    pub newest: Option<Sliced>,
    pub revisions: Revisions,
}

/// Counts up when a list has changed, so that the app fetches it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revisions {
    pub files: u32,
    pub timelapses: u32,
    pub log: u32,
    pub guard: u32,
    pub settings: u32,
}

/// What the Print tab shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    Guard {
        since: Timestamp,
    },
    NoAnswer {
        since: Timestamp,
    },
    RanOut {
        from: Source,
        /// What has to go in there again, as far as anybody knows.
        wants: Option<Filament>,
        message: Message,
        since: Timestamp,
    },
    Paused {
        since: Timestamp,
    },
    NeedsLook {
        message: Message,
        since: Timestamp,
    },
    GettingReady {
        step: Step,
        copied: Option<Copied>,
        /// Until the first lines are drawn. Empty for a print whose start nobody saw.
        starts_in: Option<Minutes>,
        since: Timestamp,
    },
    Printing,
    Stopped {
        at: Timestamp,
        message: Option<Message>,
    },
    Finished {
        at: Timestamp,
        /// The part comes off without force.
        cool: bool,
        cool_in: Option<Minutes>,
    },
    #[default]
    Nothing,
}

/// A material in a colour, whatever spool it is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filament {
    pub kind: String,
    pub colour: Option<Rgb>,
}

/// The four lines of the page Getting ready, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Copying,
    Heating,
    Levelling,
    FirstLayer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub done: u64,
    pub of: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Counts up with every print. Each press carries it, see `Press`.
    pub number: u64,
    pub name: String,
    /// `None` when it was started on the printer itself and the server does not have the file.
    pub file: Option<FileId>,
    pub layer: Option<u32>,
    pub layers: Option<u32>,
    pub percent: Option<u8>,
    /// What the printer says is left.
    pub left: Option<Minutes>,
    pub done_at: Option<Timestamp>,
    pub started: Option<Timestamp>,
    pub ended: Option<Timestamp>,
    pub paused: Minutes,
    pub feeding: Option<Source>,
    /// Grams of the whole print by spool.
    pub needs: Vec<(Source, u16)>,
    pub level_bed: bool,
    /// Whether it is filmed. Nobody knows that when it was started on the printer itself.
    pub timelapse: Option<bool>,
    /// The printer's numbers of the parts on the plate. Empty when nobody knows them.
    pub parts: Vec<u32>,
    pub skipped: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub name: String,
    pub at: Timestamp,
    pub finished: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heat {
    pub left: Warmth,
    pub right: Warmth,
    pub bed: Warmth,
    pub chamber: Warmth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warmth {
    pub now: Option<u16>,
    /// 0 is off.
    pub target: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Air {
    pub path: Option<AirPath>,
    pub part: Option<u8>,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub exhaust: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AirPath {
    Cooling,
    KeepWarm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fan {
    Part,
    Left,
    Right,
    Exhaust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Silent,
    Standard,
    Sport,
    Ludicrous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// One value for each nozzle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sides<T> {
    pub left: T,
    pub right: T,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nozzle {
    /// In tenths of a millimetre.
    pub size: Option<u8>,
    /// The spool whose filament is in it.
    pub holds: Option<Source>,
    /// Whether there is filament in it at all, also when nobody knows from where.
    pub filled: Option<bool>,
}

/// Where filament comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// 1 to 4, as on the AMS itself.
    Slot(u8),
    Outside(Side),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ams {
    /// The nozzle it feeds.
    pub side: Side,
    pub slots: [Option<Spool>; 4],
    pub humidity: Option<u8>,
    pub warmth: Option<u16>,
    pub drying: Option<Drying>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drying {
    pub left: Minutes,
    pub of: Option<Minutes>,
    pub degrees: Option<u8>,
    pub started: Option<Timestamp>,
    pub humidity_before: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spool {
    /// The printer's word for the material, such as `PLA` or `PLA-S`. Empty when nobody has said yet.
    pub kind: String,
    /// The maker's name for it, from the chip.
    pub name: Option<String>,
    pub colour: Option<Rgb>,
    pub chip: bool,
    pub grams: Option<u16>,
    /// What a full spool holds.
    pub full: Option<u16>,
    pub nozzle: Option<[u16; 2]>,
    pub dry: Option<DryAdvice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DryAdvice {
    pub degrees: u8,
    pub hours: u8,
}

/// A filament on its way in or out while nothing prints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loading {
    /// `None` when it only comes out.
    pub to: Option<Source>,
    /// What was in the nozzle before.
    pub from: Option<Source>,
    pub side: Side,
    pub step: LoadStep,
    /// It does not go on without somebody at the printer.
    pub hitch: Option<Hitch>,
    /// What the printer says about it.
    pub message: Option<Message>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hitch {
    /// The printer wants to know whether filament comes out of the nozzle.
    Asks,
    Stuck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadStep {
    Heating,
    PullingBack,
    GoingIn,
    Rinsing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stick {
    #[default]
    Unknown,
    None,
    Good,
    Faulty,
    ReadOnly,
}

/// Something the printer says by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// As the manual writes it, `0300 8003`.
    pub code: String,
    /// The printer's own text, if the list knows the code.
    pub text: Option<String>,
}

/// A sliced file on the server. One plate of it, because a print is always one plate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sliced {
    pub id: FileId,
    pub name: String,
    /// The name of the file on the stick, `hinge-bracket.gcode.3mf`.
    pub on_stick: String,
    pub plate: u8,
    pub minutes: Minutes,
    /// The filaments that this plate uses.
    pub filaments: Vec<Need>,
    /// How many the whole file has. The printer wants a word about each of them.
    pub of_filaments: u8,
    /// Sizes it was sliced for, in tenths of a millimetre.
    pub nozzles: Sides<Option<u8>>,
    /// In hundredths of a millimetre.
    pub layer_height: Option<u16>,
    /// The printer's numbers of its parts, in the order in which the page counts them.
    pub parts: Vec<u32>,
    pub size: u64,
    pub arrived: Timestamp,
    pub from: Origin,
    /// Nobody has started it yet.
    pub fresh: bool,
    /// For OrcaSlicer's plates that print slowly at first: whether a timelapse is possible at all.
    pub timelapse: bool,
}

/// One filament of a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Need {
    /// Its number in the file, from 1.
    pub number: u8,
    pub kind: String,
    pub colour: Rgb,
    pub side: Side,
    /// In tenths of a gram.
    pub weight: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Laptop,
    Phone,
}

/// Made from the content of the file and the number of the plate, such as `9f2c61ab03d4e5f6-1`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileId(pub String);

/// One part of a plate from above, for choosing which one to skip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    /// The printer's number for it.
    pub id: u32,
    pub name: String,
    /// One for each separate piece of it, such as the letters of a word. Corners in thousandths of the
    /// plate's width, from the top left.
    pub outlines: Vec<Vec<[u16; 2]>>,
}

/// Why a file that arrived is not kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    #[error("the file is not sliced")]
    NotSliced,
    /// The maker's number of the printer it was sliced for, such as `C12`.
    #[error("the file is sliced for another printer, {model:?}")]
    OtherPrinter { model: String },
    #[error("the file is larger than 1 GB")]
    TooBig,
    #[error("the file cannot be read")]
    Unreadable,
    #[error("there is no room for the file")]
    NoRoom,
}

/// A video on the server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timelapse {
    pub name: String,
    pub title: String,
    pub seconds: Option<u16>,
    pub size: u64,
    pub started: Option<Timestamp>,
    pub ended: Timestamp,
    pub layers: Option<u32>,
    pub file: Option<FileId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doing {
    pub id: u64,
    pub what: Do,
    pub since: Timestamp,
    pub failed: Option<Failure>,
}

/// Why a key that was pressed had no effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// The printer's report did not change.
    NoEffect,
    /// The printer said no.
    Refused {
        reason: Option<String>,
    },
    CopyingStopped {
        done: u64,
        of: u64,
    },
    /// Something has come in the way of a start while its file was copied.
    Locked {
        why: Why,
    },
    /// The printer had begun with another print before this one was on the stick.
    OtherPrint,
    ChamberTooWarm,
    AmsTooWarm,
    ChamberStaysOff,
    FilamentAtOutlet,
    RulesMissing,
    AlertNotSent,
}

/// One press.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Press {
    /// The number of the print that was on the page, 0 for none. If another one runs by now, nothing
    /// happens: a press belongs to the print it was meant for.
    pub job: u64,
    #[serde(rename = "do")]
    pub what: Do,
}

/// Everything the app can ask for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    Start {
        file: FileId,
        spools: Vec<Source>,
        level_bed: bool,
        flow_test: bool,
        timelapse: bool,
    },
    Pause,
    Resume,
    Stop,
    Skip {
        part: u32,
    },
    Light {
        on: bool,
    },
    Speed {
        to: Speed,
    },
    /// `None` is off.
    Heat {
        what: Heater,
        to: Option<u16>,
    },
    WarmUp {
        #[serde(rename = "for")]
        material: WarmUp,
    },
    Air {
        path: AirPath,
    },
    Fan {
        which: Fan,
        percent: u8,
    },
    Home,
    Move {
        axis: Axis,
        mm: i8,
    },
    /// Out with a positive number, back with a negative one.
    Push {
        nozzle: Side,
        mm: i8,
    },
    Load {
        from: Source,
    },
    Unload {
        from: Source,
    },
    CameOut {
        yes: bool,
    },
    ReadChip {
        slot: u8,
    },
    SetSpool {
        at: Source,
        kind: String,
        colour: Rgb,
        grams: Option<u16>,
    },
    /// No spool hangs outside at this nozzle any more. The printer cannot see that by itself.
    TakeOff {
        side: Side,
    },
    Dry {
        degrees: u8,
        hours: u8,
        ends_are_out: bool,
    },
    StopDrying,
    BedIsClear {
        yes: bool,
    },
    TellMe {
        about: Wish,
        on: bool,
    },
    WifiOn,
    TestAlert,
    /// Connect to a printer that does not answer now, and not only in a few seconds.
    TryNow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heater {
    Left,
    Right,
    Bed,
    Chamber,
}

/// What the left nozzle and the bed are warmed up for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarmUp {
    Pla,
    Petg,
    Abs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    /// The bed.
    Z,
}

/// What the owner wants to be told about once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wish {
    BedCool,
    DryingDone,
}

impl Side {
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

impl<T> Sides<T> {
    pub fn get(&self, side: Side) -> &T {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    pub fn get_mut(&mut self, side: Side) -> &mut T {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }
}

impl Speed {
    pub const ALL: [Self; 4] = [Self::Silent, Self::Standard, Self::Sport, Self::Ludicrous];

    /// The printer's number for it.
    pub fn level(self) -> u8 {
        match self {
            Self::Silent => 1,
            Self::Standard => 2,
            Self::Sport => 3,
            Self::Ludicrous => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Silent => "Silent",
            Self::Standard => "Standard",
            Self::Sport => "Sport",
            Self::Ludicrous => "Ludicrous",
        }
    }

    pub fn percent(self) -> u8 {
        match self {
            Self::Silent => 50,
            Self::Standard => 100,
            Self::Sport => 124,
            Self::Ludicrous => 166,
        }
    }
}

impl Fan {
    pub const ALL: [Self; 4] = [Self::Part, Self::Left, Self::Right, Self::Exhaust];

    pub fn name(self) -> &'static str {
        match self {
            Self::Part => "Part fan",
            Self::Left => "Left side fan",
            Self::Right => "Right side fan",
            Self::Exhaust => "Exhaust fan",
        }
    }
}

impl Air {
    pub fn fan(&self, fan: Fan) -> Option<u8> {
        match fan {
            Fan::Part => self.part,
            Fan::Left => self.left,
            Fan::Right => self.right,
            Fan::Exhaust => self.exhaust,
        }
    }
}

impl Heater {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Bed, Self::Chamber];

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "Left nozzle",
            Self::Right => "Right nozzle",
            Self::Bed => "Bed",
            Self::Chamber => "Chamber",
        }
    }

    /// The hottest it may be set to.
    pub fn most(self) -> u16 {
        match self {
            Self::Left | Self::Right => 300,
            Self::Bed => 120,
            Self::Chamber => 65,
        }
    }

    /// The lowest target that is not off. The chamber cannot hold less than 40 degrees.
    pub fn least(self) -> u16 {
        match self {
            Self::Chamber => 40,
            _ => 1,
        }
    }
}

impl Heat {
    pub fn of(&self, heater: Heater) -> Warmth {
        match heater {
            Heater::Left => self.left,
            Heater::Right => self.right,
            Heater::Bed => self.bed,
            Heater::Chamber => self.chamber,
        }
    }

    pub fn nozzle(&self, side: Side) -> Warmth {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }

    pub fn is_on(&self) -> bool {
        Heater::ALL
            .iter()
            .any(|&heater| self.of(heater).target.is_some_and(|target| target > 0))
    }
}

impl WarmUp {
    pub const ALL: [Self; 3] = [Self::Pla, Self::Petg, Self::Abs];

    pub fn name(self) -> &'static str {
        match self {
            Self::Pla => "PLA",
            Self::Petg => "PETG",
            Self::Abs => "ABS",
        }
    }

    /// Nozzle and bed.
    pub fn degrees(self) -> (u16, u16) {
        match self {
            Self::Pla => (220, 60),
            Self::Petg => (250, 70),
            Self::Abs => (270, 100),
        }
    }
}

impl Spool {
    /// How full it is, 0 to 100.
    pub fn percent(&self) -> Option<u8> {
        let full = u32::from(self.full.unwrap_or(1000)).max(1);
        self.grams
            .map(|grams| ((u32::from(grams) * 100 + full / 2) / full).min(100) as u8)
    }
}

impl Sliced {
    pub fn grams(&self) -> u16 {
        let tenths: u32 = self.filaments.iter().map(|f| u32::from(f.weight)).sum();
        ((tenths + 5) / 10) as u16
    }

    pub fn uses(&self, side: Side) -> bool {
        self.filaments.iter().any(|f| f.side == side)
    }
}

impl Need {
    pub fn grams(&self) -> u16 {
        (self.weight + 5) / 10
    }
}

impl View {
    pub fn spool(&self, source: Source) -> Option<&Spool> {
        match source {
            Source::Slot(slot) => self
                .ams
                .as_ref()?
                .slots
                .get(usize::from(slot).checked_sub(1)?)?
                .as_ref(),
            Source::Outside(side) => self.outside.get(side).as_ref(),
        }
    }

    /// The nozzle that a spool can reach.
    pub fn side_of(&self, source: Source) -> Side {
        match source {
            Source::Slot(_) => self.ams.as_ref().map_or(Side::Left, |ams| ams.side),
            Source::Outside(side) => side,
        }
    }

    /// Every place a nozzle can take filament from.
    pub fn sources(&self, side: Side) -> Vec<Source> {
        let slots = self
            .ams
            .as_ref()
            .filter(|ams| ams.side == side)
            .map_or(0, |ams| ams.slots.len() as u8);
        (1..=slots)
            .map(Source::Slot)
            .chain([Source::Outside(side)])
            .collect()
    }

    /// Whether a print is under way, also while it is paused or being prepared.
    pub fn is_printing(&self) -> bool {
        match self.screen {
            Screen::RanOut { .. }
            | Screen::Paused { .. }
            | Screen::NeedsLook { .. }
            | Screen::GettingReady { .. }
            | Screen::Printing => true,
            Screen::Guard { .. }
            | Screen::NoAnswer { .. }
            | Screen::Stopped { .. }
            | Screen::Finished { .. }
            | Screen::Nothing => false,
        }
    }

    pub fn is_paused(&self) -> bool {
        matches!(
            self.screen,
            Screen::RanOut { .. } | Screen::Paused { .. } | Screen::NeedsLook { .. }
        )
    }

    /// Whether the printer can be asked for anything at the moment.
    pub fn answers(&self) -> bool {
        !matches!(self.screen, Screen::Guard { .. } | Screen::NoAnswer { .. })
    }

    /// What every press from this page has to carry.
    pub fn press(&self, what: Do) -> Press {
        Press {
            job: self.job.as_ref().map_or(0, |job| job.number),
            what,
        }
    }

    pub fn drying(&self) -> Option<&Drying> {
        self.ams.as_ref()?.drying.as_ref()
    }

    /// The last press of this kind that still waits for the printer.
    pub fn waits_for(&self, asked: impl Fn(&Do) -> bool) -> Option<&Doing> {
        self.doing
            .iter()
            .rfind(|doing| doing.failed.is_none() && asked(&doing.what))
    }

    pub fn failed(&self) -> Option<(&Do, &Failure)> {
        self.doing
            .iter()
            .rev()
            .find_map(|doing| Some((&doing.what, doing.failed.as_ref()?)))
    }
}

impl Loading {
    /// Whether the printer asks if the filament has been pushed in. That comes before anything is heated.
    pub fn asks_for_filament(&self) -> bool {
        let said = self.message.as_ref();
        self.hitch == Some(Hitch::Asks) && said.is_some_and(|said| said.code.ends_with("8006"))
    }
}

impl Nozzle {
    pub fn has_filament(&self) -> bool {
        self.filled.unwrap_or(self.holds.is_some())
    }
}

impl Job {
    /// The number that a part has on the page, from 1.
    pub fn number_of(&self, part: u32) -> Option<u8> {
        let at = self.parts.iter().position(|id| *id == part)?;
        u8::try_from(at + 1).ok()
    }

    /// Grams that a spool still has to give.
    pub fn still_needs(&self, source: Source) -> Option<u16> {
        let whole: u32 = self
            .needs
            .iter()
            .filter(|(from, _)| *from == source)
            .map(|(_, grams)| u32::from(*grams))
            .sum();
        let left = 100_u32.saturating_sub(u32::from(self.percent.unwrap_or(0)));
        (whole > 0).then_some(((whole * left + 50) / 100) as u16)
    }

    pub fn grams(&self) -> Option<u16> {
        (!self.needs.is_empty()).then(|| self.needs.iter().map(|(_, grams)| grams).sum())
    }

    /// From the start to the end, or until now, pauses included.
    pub fn took(&self, now: Timestamp) -> Option<Minutes> {
        Some(self.ended.unwrap_or(now).minutes_since(self.started?))
    }
}
