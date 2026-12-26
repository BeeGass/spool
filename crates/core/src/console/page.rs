//! What the app shows: the `View`, made from everything the console knows.

use super::Console;
use super::prints::{Cause, Print, Stage};
use crate::cool;
use crate::first::Reach;
use crate::view::{Job, Last, Screen, View};

/// With more parts than this on a plate, the printer cannot leave one out.
const MOST_PARTS: usize = 64;

impl Console {
    pub fn view(&self) -> View {
        let facts = &self.facts;
        View {
            at: self.now.wall,
            heard: self.link.heard.map(|heard| heard.wall),
            reach: Reach {
                developer: facts.developer,
                liveview: facts.liveview,
                stores_files: facts.stores_files,
                ..self.reach
            },
            screen: self.screen(),
            job: self.shown().map(|print| self.job(print)),
            last: self.last(),
            heat: facts.heat,
            heat_ends: self.heat_ends(),
            air: facts.air,
            light: facts.light,
            speed: facts.speed,
            nozzles: facts.nozzles,
            ams: self.ams(),
            outside: self.outside(),
            loading: self.loading(),
            door_open: facts.door_open,
            cover_open: facts.cover_open,
            stick: facts.stick,
            bed_clear: self.bed_clear,
            wishes: self.wishes.clone(),
            doing: self.doing.iter().map(|press| press.doing.clone()).collect(),
            guard: self.guard_now(),
            still: self.still,
            newest: self.files.first().map(|file| (**file).clone()),
            revisions: self.revisions,
        }
    }

    /// The print that has a page now.
    fn shown(&self) -> Option<&Print> {
        self.print.as_ref().filter(|print| !print.gone)
    }

    /// The last print, once its page is gone.
    fn last(&self) -> Option<Last> {
        let print = self.print.as_ref().filter(|print| print.gone)?;
        print.past.last()
    }

    /// The first line that fits decides, as in docs/explanation/architecture.md.
    fn screen(&self) -> Screen {
        if let Some(off) = &self.guard.off {
            return Screen::Guard { since: off.at };
        }
        if !self.answers() {
            return Screen::NoAnswer {
                since: self.silent_since().wall,
            };
        }
        let Some(print) = self.shown() else {
            return Screen::Nothing;
        };
        let now = self.now.wall;
        if let Some(pause) = &print.pause {
            let since = print.past.paused_since.unwrap_or(now);
            return match &pause.cause {
                Some(Cause::RanOut { from, code }) => Screen::RanOut {
                    from: *from,
                    wants: print.wants(*from),
                    message: self.message(code),
                    since,
                },
                Some(Cause::Message { code }) => Screen::NeedsLook {
                    message: self.message(code),
                    since,
                },
                Some(Cause::ByHand) | None => Screen::Paused { since },
            };
        }
        match print.stage {
            Stage::Copying | Stage::Sent | Stage::Preparing => Screen::GettingReady {
                step: print.step,
                copied: print.copied,
                starts_in: print.starts_in(&self.prepared, now),
                since: print.past.started.unwrap_or(now),
            },
            Stage::Printing => Screen::Printing,
            Stage::Over => self.over(print),
        }
    }

    fn over(&self, print: &Print) -> Screen {
        let Some(ended) = &print.past.ended else {
            return Screen::Nothing;
        };
        if !ended.finished {
            return Screen::Stopped {
                at: ended.at,
                message: ended.code.as_deref().map(|code| self.message(code)),
            };
        }
        let (bed, chamber) = (self.facts.heat.bed.now, self.facts.heat.chamber.now);
        let cooling = print.cooling.as_ref();
        Screen::Finished {
            at: ended.at,
            cool: bed.is_some_and(|bed| cool::is_cool(bed, chamber)),
            cool_in: cooling.and_then(|cooling| cooling.minutes_left(chamber, self.now.up)),
        }
    }

    fn job(&self, print: &Print) -> Job {
        let past = &print.past;
        let now = self.now.wall;
        let pause = past
            .paused_since
            .map_or(0, |since| now.minutes_since(since));
        let parts = print.file.as_ref().map(|file| &file.parts);
        Job {
            number: past.number,
            name: past.name.clone(),
            file: print.file.as_ref().map(|file| file.id.clone()),
            layer: print.layer,
            layers: print.layers,
            percent: print.percent,
            left: print.left.map(|(minutes, _)| minutes),
            done_at: print.done_at(&self.prepared, now),
            started: past.started,
            ended: past.ended.as_ref().map(|ended| ended.at),
            paused: past.paused_minutes() + pause,
            feeding: print.feeding,
            needs: print.needs(),
            level_bed: past.level_bed,
            timelapse: past.timelapse,
            parts: parts
                .filter(|parts| parts.len() <= MOST_PARTS)
                .cloned()
                .unwrap_or_default(),
            skipped: print.skipped.clone(),
        }
    }
}
