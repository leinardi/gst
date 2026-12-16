// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::{cell::Cell, path::Path};

use super::*;

fn args(list: &[&str]) -> Vec<String> {
    ["cautes"]
        .iter()
        .chain(list)
        .map(|arg| (*arg).to_owned())
        .collect()
}

fn window(args: Args) -> Request {
    Request {
        args,
        mode: Mode::Window,
    }
}

fn recordings() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("machine/tests/testdata")
}

#[test]
fn the_arguments_choose_a_machine_and_a_state() {
    assert_eq!(arguments(&args(&[]), true), None);
    assert_eq!(arguments(&args(&["harness"]), true), None);
    assert_eq!(
        arguments(&args(&["demo"]), true),
        Some(Ok(window(Args::default())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--machine", "D", "--state=14"]), true),
        Some(Ok(window(Args {
            machine: Machine::Workstation,
            state: State::INTERRUPTED,
            ..Args::default()
        })))
    );
    assert_eq!(
        arguments(&args(&["demo", "--machine=e"]), true),
        Some(Ok(window(Args {
            machine: Machine::Virtual,
            state: State::IDLE,
            ..Args::default()
        })))
    );
    assert_eq!(
        arguments(&args(&["demo", "--machine", "f"]), true),
        Some(Err(ArgsError::Machine("f".to_owned())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--state", "20"]), true),
        Some(Err(ArgsError::State("20".to_owned())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--state"]), true),
        Some(Err(ArgsError::State(String::new())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--speed", "2"]), true),
        Some(Err(ArgsError::Unknown("--speed".to_owned())))
    );
}

#[test]
fn the_arguments_ask_for_a_capture_or_its_list() {
    assert_eq!(
        arguments(
            &args(&["demo", "--capture", "out", "--never-ready", "--machine=c"]),
            true
        ),
        Some(Ok(Request {
            args: Args {
                machine: Machine::OlderLaptop,
                state: State::IDLE,
                ..Args::default()
            },
            mode: Mode::Capture(Capture {
                dir: PathBuf::from("out"),
                never_ready: true,
                set: ShotSet::Review,
            }),
        }))
    );
    assert_eq!(
        arguments(&args(&["demo", "--capture=out"]), true),
        Some(Ok(Request {
            args: Args::default(),
            mode: Mode::Capture(Capture {
                dir: PathBuf::from("out"),
                never_ready: false,
                set: ShotSet::Review,
            }),
        }))
    );
    assert_eq!(
        arguments(&args(&["demo", "--store", "--capture", "out"]), true),
        Some(Ok(Request {
            args: Args::default(),
            mode: Mode::Capture(Capture {
                dir: PathBuf::from("out"),
                never_ready: false,
                set: ShotSet::Store,
            }),
        }))
    );
    assert_eq!(
        arguments(&args(&["demo", "--list-shots"]), true),
        Some(Ok(Request {
            args: Args::default(),
            mode: Mode::ListShots(ShotSet::Review),
        }))
    );
    assert_eq!(
        arguments(&args(&["demo", "--list-shots", "--store"]), true),
        Some(Ok(Request {
            args: Args::default(),
            mode: Mode::ListShots(ShotSet::Store),
        }))
    );
    assert_eq!(
        arguments(&args(&["demo", "--store"]), true),
        Some(Err(ArgsError::StoreAlone))
    );
    assert_eq!(
        arguments(&args(&["demo", "--capture"]), true),
        Some(Err(ArgsError::CaptureDir))
    );
    assert_eq!(
        arguments(&args(&["demo", "--capture", "--never-ready"]), true),
        Some(Err(ArgsError::CaptureDir))
    );
    assert_eq!(
        arguments(&args(&["demo", "--never-ready"]), true),
        Some(Err(ArgsError::NeverReadyAlone))
    );
    assert_eq!(
        arguments(&args(&["demo", "--list-shots", "--capture", "out"]), true),
        Some(Err(ArgsError::CaptureAndList))
    );
}

#[test]
fn a_release_build_refuses_the_demo() {
    assert_eq!(
        arguments(&args(&["demo", "--machine", "b"]), false),
        Some(Err(ArgsError::ReleaseBuild))
    );
    assert_eq!(arguments(&args(&[]), false), None);
}

#[test]
fn settings_outside_memory_are_refused_and_nothing_changes() {
    let set = Cell::new(false);
    for backend in [None, Some(OsStr::new("dconf")), Some(OsStr::new(""))] {
        let prepared = prepare_in(Args::default(), backend, &recordings(), |_| {
            set.set(true);
            Ok(())
        });
        assert!(matches!(prepared, Err(PrepareError::NotMemoryBackend)));
    }
    assert!(!set.get(), "the time was not touched");
}

#[test]
fn missing_recordings_are_refused() {
    let empty = TempDir::new().expect("a temporary directory");
    let prepared = prepare_in(
        Args::default(),
        Some(OsStr::new("memory")),
        empty.path(),
        |_| Ok(()),
    );
    assert!(matches!(prepared, Err(PrepareError::Recordings(_))));
}

#[test]
fn the_demo_has_its_fixed_time_and_its_own_directories() {
    let installed = std::sync::OnceLock::new();
    let session = prepare_in(
        Args::default(),
        Some(OsStr::new("memory")),
        &recordings(),
        |sources| installed.set(sources),
    )
    .expect("prepared");
    let sources = installed.get().expect("the time was set");
    let now = (sources.now)();
    assert_eq!(now, FIXED_TIME);
    let local = now.to_zoned_datetime((sources.local_zone)());
    assert_eq!(
        (
            local.year(),
            local.month(),
            local.day(),
            local.hour(),
            local.minute()
        ),
        (2026, 12, 1, 10, 15),
        "Tuesday 1 December, 10:15 in Berlin"
    );
    let paths = session.paths();
    assert!(paths.sequences.starts_with(session.root.path()));
    assert!(paths.runs.starts_with(session.root.path()));
    assert!(
        paths.runtime.as_deref().is_some_and(Path::is_dir),
        "its own runtime directory, so no lock of a real run is seen"
    );
    for machine in Machine::ALL {
        assert!(
            load(&session.recording(machine)).is_ok(),
            "{machine:?} loads"
        );
    }
}

#[test]
fn states_keep_their_machine_and_their_milestone() {
    assert_eq!(State::all().count(), 19);
    assert_eq!(
        State::UNAVAILABLE.machine(Machine::HybridLaptop),
        Machine::Virtual
    );
    assert_eq!(
        State::NOT_SETTLED.machine(Machine::Workstation),
        Machine::Desktop
    );
    assert_eq!(
        State::IDLE.machine(Machine::OlderLaptop),
        Machine::OlderLaptop
    );
    let shown_now: Vec<u32> = State::all()
        .filter(|state| state.milestone() == Milestone::M4a)
        .map(State::number)
        .collect();
    assert_eq!(shown_now, [1, 2, 3, 4, 5, 14, 15]);
    assert_eq!(State::new(16).map(State::milestone), Some(Milestone::M7));
    assert_eq!(State::new(0), None);
}

#[test]
fn the_arguments_open_a_view_and_a_dialog() {
    let page = |view, dialog| {
        Some(Ok(window(Args {
            view,
            dialog,
            ..Args::default()
        })))
    };
    assert_eq!(
        arguments(&args(&["demo", "--view", "sensors"]), true),
        page(View::Sensors, None)
    );
    assert_eq!(
        arguments(
            &args(&["demo", "--view=hardware", "--dialog", "about"]),
            true
        ),
        page(View::Hardware, Some(Dialog::About))
    );
    // The dialogs of a sensor's row open over the Sensors view; the others over the Test view.
    assert_eq!(
        arguments(&args(&["demo", "--dialog", "rename-sensor"]), true),
        page(View::Sensors, Some(Dialog::RenameSensor))
    );
    assert_eq!(
        arguments(&args(&["demo", "--dialog=derived-power"]), true),
        page(View::Sensors, Some(Dialog::DerivedPower))
    );
    for dialog in [Dialog::Preferences, Dialog::Shortcuts] {
        assert_eq!(
            arguments(&args(&["demo", "--dialog", dialog.id()]), true),
            page(View::Test, Some(dialog))
        );
    }
    assert_eq!(
        arguments(
            &args(&["demo", "--view", "hardware", "--dialog", "derived-power"]),
            true
        ),
        Some(Err(ArgsError::DialogView(
            Dialog::DerivedPower,
            View::Hardware
        )))
    );
    assert_eq!(
        arguments(&args(&["demo", "--view", "test"]), true),
        Some(Err(ArgsError::View("test".to_owned())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--dialog", "history"]), true),
        Some(Err(ArgsError::Dialog("history".to_owned())))
    );
}

#[test]
fn the_arguments_open_a_result_page_and_its_dialogs() {
    let page = |args: Args| Some(Ok(window(args)));
    assert_eq!(
        arguments(&args(&["demo", "--view", "history"]), true),
        page(Args {
            view: View::History,
            ..Args::default()
        })
    );
    // A seeded run's page opens over the History view, the interrupted run's over the Test view.
    assert_eq!(
        arguments(
            &args(&["demo", "--result", "core-by-core", "--dialog=share"]),
            true
        ),
        page(Args {
            view: View::History,
            result: Some(PastRun::CoreByCore),
            dialog: Some(Dialog::Share),
            ..Args::default()
        })
    );
    assert_eq!(
        arguments(
            &args(&[
                "demo",
                "--state",
                "14",
                "--machine",
                "e",
                "--result",
                "interrupted"
            ]),
            true
        ),
        page(Args {
            machine: Machine::Virtual,
            state: State::INTERRUPTED,
            result: Some(PastRun::Interrupted),
            ..Args::default()
        })
    );
    assert_eq!(
        arguments(&args(&["demo", "--dialog", "clear-history"]), true),
        page(Args {
            view: View::History,
            dialog: Some(Dialog::ClearHistory),
            ..Args::default()
        })
    );
    assert_eq!(
        arguments(&args(&["demo", "--dialog", "report"]), true),
        page(Args {
            dialog: Some(Dialog::Report),
            ..Args::default()
        })
    );
    assert_eq!(
        arguments(&args(&["demo", "--result", "latest"]), true),
        Some(Err(ArgsError::Result("latest".to_owned())))
    );
    assert_eq!(
        arguments(&args(&["demo", "--dialog", "delete-result"]), true),
        Some(Err(ArgsError::NoResult(Dialog::DeleteResult)))
    );
    assert_eq!(
        arguments(
            &args(&["demo", "--result", "memory", "--dialog", "about"]),
            true
        ),
        Some(Err(ArgsError::OverResult(Dialog::About)))
    );
    // The runs each state's history holds on the machine: none in state 1, Cooling on A only,
    // the interrupted run in state 13 only.
    assert_eq!(
        arguments(&args(&["demo", "--state", "1", "--result", "memory"]), true),
        Some(Err(ArgsError::NotSeeded(
            PastRun::Memory,
            State::FIRST_START,
            Machine::Desktop
        )))
    );
    assert_eq!(
        arguments(
            &args(&["demo", "--machine", "b", "--result", "cooling"]),
            true
        ),
        Some(Err(ArgsError::NotSeeded(
            PastRun::Cooling,
            State::IDLE,
            Machine::HybridLaptop
        )))
    );
    assert_eq!(
        arguments(&args(&["demo", "--result", "interrupted"]), true),
        Some(Err(ArgsError::NotSeeded(
            PastRun::Interrupted,
            State::IDLE,
            Machine::Desktop
        )))
    );
}

#[test]
fn the_alerts_of_a_running_test_open_over_one() {
    for dialog in [Dialog::CloseRunning, Dialog::QuitRunning] {
        assert_eq!(
            arguments(&args(&["demo", "--dialog", dialog.id()]), true),
            Some(Err(ArgsError::NoLiveRun(dialog, State::IDLE)))
        );
        assert_eq!(
            arguments(
                &args(&["demo", "--state", "17", "--dialog", dialog.id()]),
                true
            ),
            Some(Err(ArgsError::NoLiveRun(dialog, State::NO_TRAY)))
        );
        for state in ["6", "7", "8"] {
            assert!(
                matches!(
                    arguments(
                        &args(&["demo", "--state", state, "--dialog", dialog.id()]),
                        true
                    ),
                    Some(Ok(_))
                ),
                "{dialog:?} over state {state}"
            );
        }
    }
}

#[test]
fn every_past_run_has_its_id_and_its_seeded_record() {
    let now_ms = u64::try_from(FIXED_TIME.as_millisecond()).expect("after the epoch");
    for run in PastRun::ALL {
        assert_eq!(PastRun::from_id(run.id()), Some(run));
    }
    for (run, machines) in [
        (PastRun::CoreByCore, &[Machine::Desktop][..]),
        (PastRun::Cooling, &[Machine::Desktop]),
        (PastRun::Overnight, &[Machine::Desktop]),
        (PastRun::Memory, &Machine::ALL),
        (PastRun::QuickCheck, &Machine::ALL),
    ] {
        for machine in Machine::ALL {
            assert_eq!(
                run.exists(State::IDLE, machine),
                machines.contains(&machine),
                "{run:?} on {machine:?}"
            );
        }
    }
    let seeded = PastRun::Interrupted
        .seeded(State::INTERRUPTED, Machine::Workstation, now_ms)
        .expect("state 13 seeds its run");
    assert_eq!(seeded.title, "All Cores");
    assert_eq!(seeded.started_unix_ms, now_ms - 3 * 3600 * 1000);
}
