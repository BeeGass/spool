//! Every scene gives the page that belongs to it. The reports go through the console of the
//! service, as they would with the real printer.

use std::sync::Arc;

use pretend::{Scene, samples};
use serde_json::json;
use spool_core::console::Console;
use spool_core::history::Memory;
use spool_core::messages::Messages;
use spool_core::settings::Settings;
use spool_core::time::{Moment, Now, Timestamp};
use spool_core::tint::Rgb;
use spool_core::view::{
    AirPath, Hitch, LoadStep, Screen, Side, Source, Speed, Step, Stick, View, Warmth,
};

use crate::clients::{Mqtt, printer};
use crate::samples::plate;

/// What a page says about its message.
const STRANDS: &str = "Spaghetti defects were detected.";

/// The pages of all scenes, one after the other on the same printer.
async fn pages() -> Vec<(Scene, View)> {
    let printer = printer(|_| {}).await;
    let mut line = Mqtt::new(&printer).await;
    let files: Vec<_> = samples::all()
        .iter()
        .map(|sample| Arc::new(plate(sample).sliced))
        .collect();
    let texts = json!({"device_error": {"03008003": {STRANDS: []}}, "device_hms": {}});
    let messages = Arc::new(Messages::read(&texts.to_string()).expect("a list of messages"));
    let now = Now {
        wall: Timestamp::from_seconds(1_798_250_820),
        up: Moment(1_000_000),
    };
    // The subscription has arrived when this is answered.
    line.everything().await;
    let mut pages = Vec::new();
    for scene in Scene::ALL {
        // The service begins in the middle of the evening.
        let mut console = Console::new(
            Memory::default(),
            Settings::default(),
            Vec::new(),
            Arc::clone(&messages),
            now,
        );
        console.set_files(files.clone());
        console.connected(now);
        // The end of a print is only shown by a service that has known the print before.
        let way: &[Scene] = match scene {
            Scene::Finished | Scene::Stopped => &[Scene::Printing, scene],
            _ => &[scene],
        };
        for &scene in way {
            printer.go_to(scene);
            let report = line
                .until(|message| message.print("msg") == Some(&0.into()))
                .await;
            console.report(now, &report.text()).expect("a report");
            console.tick(now.later(100));
        }
        pages.push((scene, console.view()));
    }
    pages
}

fn warmth(now: u16, target: u16) -> Warmth {
    Warmth {
        now: Some(now),
        target: Some(target),
    }
}

/// Left, right, bed and chamber, each as it is now and as it should be.
fn is_as_warm_as(view: &View, expected: [(u16, u16); 4]) {
    let heat = view.heat;
    let expected = expected.map(|(now, target)| warmth(now, target));
    assert_eq!([heat.left, heat.right, heat.bed, heat.chamber], expected);
}

/// Layer, layers, percent and minutes that are left.
fn has_come_to(view: &View, name: &str, expected: (u32, u32, u8, u32), feeding: Source) {
    let job = view.job.as_ref().expect("a print");
    let seen = (job.layer, job.layers, job.percent, job.left);
    let (layer, layers, percent, left) = expected;
    assert_eq!(seen, (Some(layer), Some(layers), Some(percent), Some(left)));
    assert_eq!((job.name.as_str(), job.feeding), (name, Some(feeding)));
    assert!(job.file.is_some(), "the service knows the file");
}

fn fans(view: &View) -> [Option<u8>; 4] {
    let air = view.air;
    [air.part, air.left, air.right, air.exhaust]
}

fn grams(view: &View, slot: usize) -> Option<u16> {
    let ams = view.ams.as_ref().expect("a filament box");
    ams.slots[slot - 1].as_ref()?.grams
}

#[tokio::test]
async fn every_scene_gives_the_page_of_the_design() {
    for (scene, view) in pages().await {
        println!("{}", scene.name());
        assert_eq!(view.reach.developer, Some(true));
        assert_eq!(view.reach.liveview, Some(true));
        assert_eq!(view.reach.stores_files, Some(true));
        assert_eq!(view.light, Some(true));
        assert_eq!(view.stick, Stick::Good);
        assert_eq!(
            (view.door_open, view.cover_open),
            (Some(false), Some(false))
        );
        assert_eq!(view.speed, Some(Speed::Standard));
        assert_eq!(view.air.path, Some(AirPath::Cooling));
        has_the_spools_of_the_evening(&view, scene);
        match scene {
            Scene::Ready => {
                assert_eq!(view.screen, Screen::Nothing);
                assert!(view.job.is_none() && view.loading.is_none());
                is_as_warm_as(&view, [(27, 0), (26, 0), (25, 0), (25, 0)]);
                assert_eq!(view.nozzles.left.holds, Some(Source::Slot(2)));
                assert_eq!(view.nozzles.right.holds, None);
                assert_eq!(view.nozzles.right.filled, Some(false));
                assert_eq!(grams(&view, 2), Some(450));
            }
            Scene::Preparing => {
                let Screen::GettingReady { step, .. } = view.screen else {
                    panic!("{:?}", view.screen);
                };
                assert_eq!(step, Step::Heating);
                is_as_warm_as(&view, [(142, 220), (131, 220), (52, 60), (28, 0)]);
                let job = view.job.as_ref().expect("a print");
                assert_eq!(job.name, "hinge-bracket");
                assert_eq!((job.layers, job.left), (Some(280), Some(112)));
            }
            Scene::Printing => {
                assert_eq!(view.screen, Screen::Printing);
                let feeding = Source::Slot(2);
                has_come_to(&view, "globe-trophy", (431, 500, 87, 27), feeding);
                is_as_warm_as(&view, [(220, 220), (38, 0), (60, 60), (31, 0)]);
                assert_eq!(fans(&view), [Some(100), Some(70), Some(70), Some(30)]);
                assert_eq!(grams(&view, 2), Some(460));
            }
            Scene::Paused => {
                assert!(
                    matches!(view.screen, Screen::Paused { .. }),
                    "{:?}",
                    view.screen
                );
                let feeding = Source::Slot(2);
                has_come_to(&view, "globe-trophy", (431, 500, 87, 27), feeding);
            }
            Scene::Look | Scene::LookParts => {
                let Screen::NeedsLook { message, .. } = &view.screen else {
                    panic!("{:?}", view.screen);
                };
                assert_eq!(message.code, "0300 8003");
                assert_eq!(message.text.as_deref(), Some(STRANDS));
                if scene == Scene::Look {
                    let feeding = Source::Slot(2);
                    has_come_to(&view, "globe-trophy", (437, 500, 89, 22), feeding);
                } else {
                    has_come_to(&view, "cable-clip", (38, 90, 46, 26), Source::Slot(3));
                }
            }
            Scene::Parts => {
                assert_eq!(view.screen, Screen::Printing);
                has_come_to(&view, "cable-clip", (38, 90, 46, 26), Source::Slot(3));
                is_as_warm_as(&view, [(250, 250), (36, 0), (70, 70), (33, 0)]);
                let job = view.job.as_ref().expect("a print");
                assert_eq!(job.parts, [187, 203, 219, 235, 251, 267]);
                assert!(job.skipped.is_empty());
            }
            Scene::RanOut => {
                let Screen::RanOut { from, message, .. } = &view.screen else {
                    panic!("{:?}", view.screen);
                };
                assert_eq!(*from, Source::Slot(3));
                assert_eq!(message.code, "0700 8011");
                let job = view.job.as_ref().expect("a print");
                assert_eq!((job.layer, job.layers), (Some(61), Some(90)));
            }
            Scene::Finished => {
                let Screen::Finished { cool, .. } = view.screen else {
                    panic!("{:?}", view.screen);
                };
                assert!(!cool, "the bed is still warm");
                assert_eq!(view.heat.bed, warmth(41, 0));
                assert_eq!(view.heat.chamber, warmth(25, 0));
                let job = view.job.as_ref().expect("a print");
                assert_eq!((job.layer, job.percent), (Some(500), Some(100)));
                assert_eq!(grams(&view, 2), Some(450));
            }
            Scene::Stopped => {
                assert!(
                    matches!(view.screen, Screen::Stopped { .. }),
                    "{:?}",
                    view.screen
                );
                let job = view.job.as_ref().expect("a print");
                assert_eq!((job.layer, job.layers), (Some(431), Some(500)));
            }
            Scene::Loading | Scene::Stuck | Scene::Asks => {
                assert_eq!(view.screen, Screen::Nothing);
                let loading = view.loading.as_ref().expect("filament on its way");
                assert_eq!(loading.step, LoadStep::GoingIn);
                let (side, to, hitch) = match scene {
                    Scene::Asks => {
                        let outside = Source::Outside(Side::Right);
                        (Side::Right, outside, Some(Hitch::Asks))
                    }
                    Scene::Stuck => (Side::Left, Source::Slot(1), Some(Hitch::Stuck)),
                    _ => (Side::Left, Source::Slot(1), None),
                };
                assert_eq!((loading.side, loading.hitch), (side, hitch));
                // Nobody has pressed anything here, so the printer alone says where it comes from.
                assert_eq!(loading.to, Some(to));
                let nozzle = match side {
                    Side::Left => view.heat.left,
                    Side::Right => view.heat.right,
                };
                assert_eq!(nozzle, warmth(220, 220));
            }
            Scene::Drying => {
                assert_eq!(view.screen, Screen::Nothing);
                let ams = view.ams.as_ref().expect("a filament box");
                let drying = ams.drying.as_ref().expect("it dries");
                assert_eq!((drying.left, drying.degrees), (680, Some(45)));
                assert_eq!((ams.humidity, ams.warmth), (Some(19), Some(45)));
                assert_eq!(view.nozzles.left.holds, None);
                assert_eq!(view.nozzles.left.filled, Some(false));
            }
        }
    }
}

/// Black, white and blue in the box, slot 4 empty, and white support outside on the right.
fn has_the_spools_of_the_evening(view: &View, scene: Scene) {
    let ams = view.ams.as_ref().expect("a filament box");
    assert_eq!(ams.side, Side::Left);
    if scene != Scene::Drying {
        assert_eq!((ams.humidity, ams.warmth), (Some(24), Some(29)));
        assert_eq!(ams.drying, None);
    }
    let colour = |text: &str| Some(Rgb::parse(text).expect("a colour"));
    let slot = |n: usize| ams.slots[n - 1].as_ref();
    let black = slot(1).expect("a black spool");
    assert_eq!(
        (black.kind.as_str(), black.name.as_deref()),
        ("PLA", Some("PLA Basic"))
    );
    assert_eq!((black.colour, black.grams), (colour("#161616"), Some(820)));
    let white = slot(2).expect("a white spool");
    assert_eq!(
        (white.kind.as_str(), white.name.as_deref()),
        ("PLA", Some("PLA Matte"))
    );
    assert_eq!(white.colour, colour("#F5F4F0"));
    match slot(3) {
        Some(blue) => {
            assert_eq!((blue.kind.as_str(), blue.chip), ("PETG", false));
            assert_eq!((blue.colour, blue.grams), (colour("#3468B2"), None));
        }
        None => assert_eq!(scene, Scene::RanOut),
    }
    assert!(slot(4).is_none());
    assert!(view.outside.left.is_none());
    let support = view.outside.right.as_ref().expect("a spool outside");
    assert_eq!(
        (support.kind.as_str(), support.colour),
        ("PLA-S", colour("#FFFFFF"))
    );
}
