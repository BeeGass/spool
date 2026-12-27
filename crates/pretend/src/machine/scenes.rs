//! The example evening: a state to jump into for each of its pages.

use spool_core::facts::Phase;
use spool_core::view::{Side, Sides, Source};

use super::filament::{Change, Drying, FilamentBox, Spool, Step};
use super::heat::Heated;
use super::job::{Job, Order, stage};
use super::{Fans, Machine, Nozzle, error};
use crate::{Habits, Scene, samples};

/// What is left on the white spool, in grams: before the trophy, and after it.
const WHITE_BEFORE: f64 = 518.0;
const WHITE_AFTER: f64 = 450.0;

fn order(name: &str, spools: &[Source]) -> Order {
    Order {
        file: format!("{name}.gcode.3mf"),
        name: name.to_owned(),
        plate: 1,
        spools: spools.iter().copied().map(Some).collect(),
        level_bed: true,
        flow_test: false,
        timelapse: true,
    }
}

impl Machine {
    /// Everything that a scene says. The habits stay as they are.
    pub fn in_scene(scene: Scene, habits: Habits) -> Self {
        let mut machine = Self::at_rest(habits);
        match scene {
            Scene::Ready => {}
            Scene::Preparing => machine.hinge_bracket(),
            Scene::Printing => machine.globe_trophy(180.0),
            Scene::Paused => {
                machine.globe_trophy(180.0);
                machine.pause_with(error::PAUSED_BY_HAND);
            }
            Scene::Look => {
                machine.globe_trophy(185.0);
                machine.pause_with(error::LOOSE_STRANDS);
            }
            Scene::Stopped => {
                machine.globe_trophy(180.0);
                machine.all_off();
                machine.fail(error::STOPPED);
            }
            Scene::Finished => machine.finished(),
            Scene::Parts => machine.cable_clips(38),
            Scene::LookParts => {
                machine.cable_clips(38);
                machine.pause_with(error::LOOSE_STRANDS);
            }
            Scene::RanOut => {
                machine.cable_clips(61);
                machine.run_out(Source::Slot(3));
            }
            Scene::Loading => {
                machine.load(Side::Left, Source::Slot(1), Step::GoingIn);
            }
            Scene::Stuck => {
                machine.load(Side::Left, Source::Slot(1), Step::Stuck);
                machine.error = error::NO_WAY_IN;
            }
            Scene::Asks => {
                machine.load(Side::Right, Source::Outside(Side::Right), Step::Asking);
                machine.error = error::DID_IT_COME_OUT[1];
            }
            Scene::Drying => machine.dries(),
        }
        machine
    }

    /// 22:05, nothing prints.
    fn at_rest(habits: Habits) -> Self {
        Self {
            habits,
            nozzles: Sides {
                left: Nozzle {
                    heat: Heated::at(27, 0),
                    holds: Some(Source::Slot(2)),
                    before: None,
                },
                right: Nozzle {
                    heat: Heated::at(26, 0),
                    ..Nozzle::default()
                },
            },
            bed: Heated::at(25, 0),
            chamber: Heated::at(25, 0),
            fans: Fans::default(),
            keeps_warm: false,
            light: true,
            level: 2,
            homed: true,
            phase: Phase::Idle,
            stage: stage::IDLE,
            name: String::new(),
            job: None,
            prints: 41,
            error: error::NOTHING,
            filament: FilamentBox {
                is_there: true,
                slots: [
                    Some(Spool::with_chip("PLA", "PLA Basic", "#161616", 820.0)),
                    Some(Spool::with_chip("PLA", "PLA Matte", "#F5F4F0", WHITE_AFTER)),
                    Some(Spool::plain("PETG", "#3468B2")),
                    None,
                ],
                humidity: 24.0,
                warmth: Heated::at(29, 0),
                drying: None,
                reading: None,
            },
            outside: Sides {
                left: None,
                right: Some(Spool {
                    name: "Support for PLA".into(),
                    code: "GFS02".into(),
                    ..Spool::plain("PLA-S", "#FFFFFF")
                }),
            },
            change: None,
            homing: None,
            ending: None,
            videos: Vec::new(),
        }
    }

    fn white_spool(&mut self, grams: f64) {
        if let Some(Some(spool)) = self.filament.slot_mut(2) {
            spool.grams = grams;
        }
    }

    fn is_printing(&mut self, order: Order) {
        let plan = samples::plan(&order.name);
        self.name = order.name.clone();
        self.job = Some(Job::new(order, plan));
        self.phase = Phase::Running;
        self.stage = stage::PRINTING;
    }

    /// The white trophy from slot 2, so many minutes after its first layer.
    fn globe_trophy(&mut self, minutes: f64) {
        self.is_printing(order("globe-trophy", &[Source::Slot(2)]));
        let mut share = 0.0;
        if let Some(job) = &mut self.job {
            job.tasks.clear();
            job.done = minutes * 60.0;
            share = job.progress();
        }
        self.white_spool(WHITE_BEFORE - (WHITE_BEFORE - WHITE_AFTER) * share);
        self.nozzles.left.heat = Heated::at(220, 220);
        self.nozzles.right.heat = Heated::at(38, 0);
        self.bed = Heated::at(60, 60);
        self.chamber = Heated::at(31, 0);
        self.fans = Fans::while_printing("PLA");
    }

    fn finished(&mut self) {
        self.globe_trophy(207.0);
        self.all_off();
        self.phase = Phase::Finished;
        self.stage = stage::IDLE;
        self.nozzles.left.heat = Heated::at(45, 0);
        self.nozzles.right.heat = Heated::at(30, 0);
        self.bed = Heated::at(41, 0);
        self.chamber = Heated::at(25, 0);
    }

    /// Six clips from the blue spool in slot 3, at the beginning of a layer.
    fn cable_clips(&mut self, layer: u32) {
        self.is_printing(order("cable-clip", &[Source::Slot(3)]));
        if let Some(job) = &mut self.job {
            job.tasks.clear();
            job.done = job.plan.course.begins(layer) * 60.0;
        }
        self.white_spool(WHITE_BEFORE);
        self.nozzles.left = Nozzle {
            heat: Heated::at(250, 250),
            holds: Some(Source::Slot(3)),
            before: Some(Source::Slot(2)),
        };
        self.nozzles.right.heat = Heated::at(36, 0);
        self.bed = Heated::at(70, 70);
        self.chamber = Heated::at(33, 0);
        self.fans = Fans::while_printing("PETG");
    }

    /// Black from slot 1 and white support from outside, three minutes after the start.
    fn hinge_bracket(&mut self) {
        let spools = [Source::Slot(1), Source::Outside(Side::Right)];
        self.is_printing(order("hinge-bracket", &spools));
        if let Some(job) = &mut self.job {
            while job
                .tasks
                .front()
                .is_some_and(|task| task.stage != stage::HEATING_BED)
            {
                job.tasks.pop_front();
            }
        }
        self.stage = stage::HEATING_BED;
        self.nozzles.left.heat = Heated::at(142, 220);
        self.nozzles.right.heat = Heated::at(131, 220);
        self.bed = Heated::at(52, 60);
        self.chamber = Heated::at(28, 0);
    }

    fn load(&mut self, side: Side, new: Source, step: Step) {
        let nozzle = self.nozzles.get_mut(side);
        nozzle.heat = Heated::at(220, 220);
        nozzle.before = nozzle.holds.take();
        let mut change = Change::new(side, nozzle.before, Some(new), false);
        change.go_to(step);
        self.change = Some(change);
    }

    /// 40 of 720 minutes are over. Nothing may stick out of the box for that.
    fn dries(&mut self) {
        self.nozzles.left.before = self.nozzles.left.holds.take();
        self.filament.humidity = 19.0;
        self.filament.warmth = Heated::at(45, 45);
        self.filament.drying = Some(Drying {
            left: 680.0 * 60.0,
            hours: 12,
            degrees: 45,
            kind: "PLA".into(),
        });
    }
}
