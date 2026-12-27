//! A print: what the file says about it, how far it is, and what the printer does before the first layer.

use std::collections::VecDeque;

use spool_core::materials;
use spool_core::view::{Side, Source};

/// When each layer begins. It comes from the file, like the percentage and the minutes of the real one.
#[derive(Clone, Debug, PartialEq)]
pub struct Course {
    pub minutes: u32,
    /// Seconds after the start, one for each layer.
    layers: Vec<f64>,
}

impl Course {
    /// From the times at which some of the layers begin. Between them all layers take the same time.
    pub fn through(minutes: u32, layers: u32, known: &[(f64, u32)]) -> Self {
        let end = (f64::from(minutes), layers + 1);
        let mut starts = Vec::with_capacity(layers as usize);
        let mut from = (0.0, 1);
        for &to in known.iter().chain([&end]) {
            for layer in from.1..to.1 {
                let part = f64::from(layer - from.1) / f64::from(to.1 - from.1);
                starts.push((from.0 + (to.0 - from.0) * part) * 60.0);
            }
            from = to;
        }
        Self {
            minutes,
            layers: starts,
        }
    }

    /// From the lines of a sliced file: `M73 P87 R27` for the minutes that are left, and one line at the
    /// beginning of each layer. All layers of one minute take the same time.
    pub fn read(minutes: u32, lines: impl Iterator<Item = Line>) -> Self {
        let mut left = minutes;
        let mut in_minute: Vec<(u32, u32)> = Vec::new();
        for line in lines {
            match line {
                Line::Left(minutes) => left = minutes,
                Line::Layer => match in_minute.last_mut() {
                    Some((minute, layers)) if *minute == left => *layers += 1,
                    _ => in_minute.push((left, 1)),
                },
            }
        }
        let layers = in_minute
            .iter()
            .flat_map(|&(left, layers)| {
                let begins = f64::from(minutes.saturating_sub(left)) * 60.0;
                (0..layers).map(move |n| begins + 60.0 * f64::from(n) / f64::from(layers))
            })
            .collect();
        Self { minutes, layers }
    }

    pub fn layers(&self) -> u32 {
        self.layers.len() as u32
    }

    /// The layer that is printed so many seconds after the start.
    pub fn layer(&self, seconds: f64) -> u32 {
        // Half a second more, for times that were calculated in minutes.
        self.layers.partition_point(|&start| start <= seconds + 0.5) as u32
    }

    /// When this layer begins, in minutes.
    pub fn begins(&self, layer: u32) -> f64 {
        layer
            .checked_sub(1)
            .and_then(|n| self.layers.get(n as usize))
            .map_or(0.0, |seconds| seconds / 60.0)
    }

    pub fn seconds(&self) -> f64 {
        f64::from(self.minutes) * 60.0
    }
}

/// What a line of the file says, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// So many minutes are left.
    Left(u32),
    /// A layer begins.
    Layer,
}

/// Filament that the file asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Filament {
    /// Its number in the file, from 1.
    pub number: u8,
    pub kind: String,
    pub side: Side,
    pub grams: f64,
}

/// Everything about a file that the printer needs for printing it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub course: Course,
    pub filaments: Vec<Filament>,
    pub parts: Vec<u32>,
    pub shape: Shape,
}

/// What it looks like, for the camera.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// One of the samples, by its name.
    Sample(&'static str),
    /// Outlines in thousandths of the plate's width, from the back left, and how high it gets, in millimetres.
    Outlines(Vec<Vec<[u16; 2]>>, f64),
}

/// How a print was ordered.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// The file on the stick.
    pub file: String,
    pub name: String,
    pub plate: u8,
    /// One for each filament of the file.
    pub spools: Vec<Option<Source>>,
    pub level_bed: bool,
    pub flow_test: bool,
    pub timelapse: bool,
}

/// One thing that is done before the print goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Task {
    pub stage: i64,
    pub until: Until,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Until {
    Seconds(f64),
    BedIsHot,
    /// The spools of the print are in their nozzles.
    Loaded,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub order: Order,
    pub plan: Plan,
    /// Seconds of the file that are printed.
    pub done: f64,
    pub tasks: VecDeque<Task>,
    pub skipped: Vec<u32>,
}

/// The order of the maker's own start sequence for this printer.
fn tasks(order: &Order, plan: &Plan) -> VecDeque<Task> {
    let task = |stage, seconds| {
        Some(Task {
            stage,
            until: Until::Seconds(seconds),
        })
    };
    let two = Side::BOTH
        .into_iter()
        .all(|side| plan.filaments.iter().any(|f| f.side == side));
    [
        task(stage::COOLING_CHAMBER, 5.0),
        Some(Task {
            stage: stage::HEATING_BED,
            until: Until::BedIsHot,
        }),
        task(stage::HOMING, 25.0),
        task(stage::LOOKING_AT_THE_BED, 8.0),
        task(stage::RECOGNISING_THE_PLATE, 8.0),
        task(stage::ALIGNING_THE_PLATE, 6.0),
        Some(Task {
            stage: stage::CHANGING_FILAMENT,
            until: Until::Loaded,
        }),
        order
            .flow_test
            .then(|| task(stage::FLOW_TEST, 90.0))
            .flatten(),
        task(stage::CLEANING_THE_NOZZLE, 45.0),
        Some(Task {
            stage: stage::WAITING_FOR_THE_BED,
            until: Until::BedIsHot,
        }),
        order
            .level_bed
            .then(|| task(stage::LEVELLING, 110.0))
            .flatten(),
        task(stage::SWEEPING, 30.0),
        two.then(|| task(stage::NOZZLE_OFFSET, 45.0)).flatten(),
        task(stage::NOTHING, 5.0),
        task(stage::FIRST_LINES, 12.0),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The numbers of `stg_cur` that are used here.
pub mod stage {
    pub const PRINTING: i64 = 0;
    pub const LEVELLING: i64 = 1;
    pub const HEATING_BED: i64 = 2;
    pub const SWEEPING: i64 = 3;
    pub const CHANGING_FILAMENT: i64 = 4;
    pub const FLOW_TEST: i64 = 8;
    pub const RECOGNISING_THE_PLATE: i64 = 11;
    pub const HOMING: i64 = 13;
    pub const CLEANING_THE_NOZZLE: i64 = 14;
    pub const PAUSED: i64 = 16;
    pub const COOLING_CHAMBER: i64 = 29;
    pub const NOZZLE_OFFSET: i64 = 39;
    pub const FIRST_LINES: i64 = 51;
    pub const WAITING_FOR_THE_BED: i64 = 54;
    pub const CLEANING_THE_AIR: i64 = 66;
    pub const ALIGNING_THE_PLATE: i64 = 73;
    pub const LOOKING_AT_THE_BED: i64 = 74;
    pub const NOTHING: i64 = 255;
    pub const IDLE: i64 = -1;
}

/// The filaments take turns this often over a print.
const TURNS: f64 = 8.0;

impl Job {
    pub fn new(order: Order, plan: Plan) -> Self {
        Self {
            done: 0.0,
            tasks: tasks(&order, &plan),
            skipped: Vec::new(),
            order,
            plan,
        }
    }

    pub fn is_getting_ready(&self) -> bool {
        self.done <= 0.0 && !self.tasks.is_empty()
    }

    /// From 0 to 1.
    pub fn progress(&self) -> f64 {
        (self.done / self.plan.course.seconds().max(1.0)).clamp(0.0, 1.0)
    }

    pub fn percent(&self) -> u32 {
        (self.progress() * 100.0).round() as u32
    }

    /// Minutes that are left at this pace, in percent of the usual one.
    pub fn left(&self, pace: u32) -> u32 {
        let left = (self.plan.course.seconds() - self.done).max(0.0) / 60.0;
        (left * 100.0 / f64::from(pace)).round() as u32
    }

    pub fn layer(&self) -> u32 {
        if self.is_getting_ready() {
            0
        } else {
            self.plan.course.layer(self.done)
        }
    }

    /// The filament that comes out of a nozzle at the moment, as a place in the lists.
    pub fn feeding(&self) -> usize {
        let whole: f64 = self.plan.filaments.iter().map(|f| f.grams).sum();
        let turn = (self.progress() * TURNS).fract() * whole;
        let mut upto = 0.0;
        self.plan
            .filaments
            .iter()
            .position(|filament| {
                upto += filament.grams;
                turn < upto
            })
            .unwrap_or(0)
    }

    /// Grams for each second of the file.
    pub fn thirst(&self) -> f64 {
        let whole: f64 = self.plan.filaments.iter().map(|f| f.grams).sum();
        whole / self.plan.course.seconds().max(1.0)
    }

    /// Where one of the filaments in the list comes from.
    pub fn spool(&self, filament: usize) -> Option<Source> {
        let number = usize::from(self.plan.filaments.get(filament)?.number);
        *self.order.spools.get(number.checked_sub(1)?)?
    }

    pub fn side_in_use(&self) -> Side {
        self.plan
            .filaments
            .get(self.feeding())
            .map_or(Side::Left, |filament| filament.side)
    }

    /// The heat that the material of the file needs in the nozzle.
    pub fn nozzle_heat(&self, side: Side) -> u16 {
        self.plan
            .filaments
            .iter()
            .filter(|filament| filament.side == side)
            .map(|filament| materials::find(&filament.kind).map_or(220, |m| m.load))
            .max()
            .unwrap_or(0)
    }

    pub fn bed_heat(&self) -> u16 {
        self.plan
            .filaments
            .iter()
            .filter(|filament| !materials::is_support(&filament.kind))
            .map(|filament| {
                materials::find(&filament.kind).map_or(60, |m| m.bed[0].midpoint(m.bed[1]))
            })
            .max()
            .unwrap_or(60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_begin_where_the_story_wants_them() {
        let course = Course::through(207, 500, &[(180.0, 431), (185.0, 437)]);
        assert_eq!(course.layers(), 500);
        assert_eq!(course.layer(0.0), 1);
        assert_eq!(course.layer(180.0 * 60.0), 431);
        assert_eq!(course.layer(185.0 * 60.0), 437);
        assert_eq!(course.layer(207.0 * 60.0), 500);
        assert!((course.begins(437) - 185.0).abs() < 1e-9);
    }

    #[test]
    fn layers_of_one_minute_take_the_same_time() {
        let lines = [
            Line::Left(2),
            Line::Layer,
            Line::Layer,
            Line::Left(1),
            Line::Layer,
        ];
        let course = Course::read(2, lines.into_iter());
        assert_eq!(course.layers, [0.0, 30.0, 60.0]);
    }

    #[test]
    fn two_filaments_take_turns_and_use_what_the_file_says() {
        let filament = |number, kind: &str, side, grams| Filament {
            number,
            kind: kind.into(),
            side,
            grams,
        };
        let plan = Plan {
            course: Course::through(112, 280, &[]),
            filaments: vec![
                filament(1, "PLA", Side::Left, 41.0),
                filament(2, "PLA-S", Side::Right, 5.0),
            ],
            parts: vec![187],
            shape: Shape::Sample("hinge-bracket"),
        };
        let order = Order {
            file: "hinge-bracket.gcode.3mf".into(),
            name: "hinge-bracket".into(),
            plate: 1,
            spools: vec![Some(Source::Slot(1)), Some(Source::Outside(Side::Right))],
            level_bed: true,
            flow_test: false,
            timelapse: true,
        };
        let mut job = Job::new(order, plan);
        let mut used = [0.0; 2];
        while job.done < job.plan.course.seconds() {
            used[job.feeding()] += job.thirst();
            job.done += 1.0;
        }
        assert!((used[0] - 41.0).abs() < 0.2, "{used:?}");
        assert!((used[1] - 5.0).abs() < 0.2, "{used:?}");
        assert_eq!(job.nozzle_heat(Side::Left), 220);
        assert_eq!(job.bed_heat(), 60);
    }
}
