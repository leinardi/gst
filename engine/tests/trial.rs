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

//! The trial mode on the fake Mlucas: its pass, fail, crash and hang scripts give those four
//! outcomes, and a pass followed by exit 2 is no pass, each with the raw evidence of its end.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "the tests pick one kind of evidence out of a trial's; a new kind is no case of theirs"
)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use engine::inventory::{Engine, Inventory};
use engine::supervisor::Bounds;
use engine::supervisor::evidence::{EndedBy, Evidence, Request, Termination};
use engine::test::LoadPattern;
use engine::trial::{Outcome, Ran, Trial};
use machine::features::MlucasBuild;
use machine::time::SystemClock;

/// Unwrapping in the helpers as in the tests: a failure is the test's failure.
trait Must<T> {
    fn must(self) -> T;
}

impl<T, E: std::fmt::Debug> Must<T> for Result<T, E> {
    fn must(self) -> T {
        self.unwrap_or_else(|error| panic!("{error:?}"))
    }
}

const FAKE: &str = env!("CARGO_BIN_EXE_fake-engine");
const GUARD: &str = env!("CARGO_BIN_EXE_cautes-engine-guard");

const BOUNDS: Bounds = Bounds {
    startup: Duration::from_secs(10),
    grace: Duration::from_secs(2),
    worker_stop: Duration::from_secs(1),
    worker_silence: Duration::from_secs(2),
    diagnostic_allowance: Duration::from_secs(3),
    diagnostic_test: Duration::from_secs(4),
    mlucas: [Duration::from_secs(2); 3],
};

/// A trial of the fake Mlucas running `script` for a dwell of 3 s.
fn trial(script: &str) -> Ran {
    trial_with(script, LoadPattern::Steady, "")
}

/// A trial of the fake Mlucas running `script` for a dwell of 3 s under `pattern`, its guard
/// given the test-only `flags`.
fn trial_with(script: &str, pattern: LoadPattern, flags: &str) -> Ran {
    let directory = tempfile::tempdir().must();
    let libexec = directory.path().join("libexec");
    let runtime = directory.path().join("runtime");
    fs::create_dir(&libexec).must();
    fs::create_dir(&runtime).must();
    let program = libexec.join(Engine::Mlucas(MlucasBuild::Sse2).program());
    fs::write(
        &program,
        format!("#!/bin/sh\nexec '{FAKE}' --fake-driver mlucas --fake-script {script} \"$@\"\n"),
    )
    .must();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).must();
    let trial = Trial {
        build: MlucasBuild::Sse2,
        cpu: 0,
        kilo: 64,
        dwell: Duration::from_secs(3),
        pattern,
    };
    let guard = libexec.join("guard");
    fs::write(
        &guard,
        format!("#!/bin/sh\nexec '{GUARD}' {flags} \"$@\"\n"),
    )
    .must();
    fs::set_permissions(&guard, fs::Permissions::from_mode(0o755)).must();
    trial
        .run(
            &Inventory::probe(&libexec),
            &guard,
            &runtime,
            BOUNDS,
            Arc::new(SystemClock::new()),
        )
        .must()
}

fn requests(ran: &Ran) -> Vec<Request> {
    ran.evidence
        .iter()
        .filter_map(|evidence| match evidence {
            Evidence::Asked { why, .. } => Some(*why),
            _ => None,
        })
        .collect()
}

fn termination(ran: &Ran) -> Option<Termination> {
    ran.evidence.iter().find_map(|evidence| match evidence {
        Evidence::Ended { end, .. } => Some(*end),
        _ => None,
    })
}

fn reported(ran: &Ran) -> String {
    ran.evidence
        .iter()
        .filter_map(|evidence| match evidence {
            Evidence::Report { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_four_scripts_give_the_four_outcomes_with_their_own_evidence() {
    // Verified work until the dwell asks it to end: pass.
    let pass = trial("run");
    assert_eq!(pass.outcome, Outcome::Pass);
    assert_eq!(requests(&pass), [Request::Scheduled]);
    assert!(matches!(
        termination(&pass),
        Some(Termination::Signalled {
            by: EndedBy::Term,
            ..
        })
    ));
    assert!(reported(&pass).contains(r#""status":"passed""#));
    assert_eq!(pass.bound, Duration::from_secs(2));
    assert!(matches!(
        pass.evidence.first(),
        Some(Evidence::Started { bound, .. }) if *bound == Duration::from_secs(2)
    ));
    // A failed line and exit 1.
    let fail = trial("fail");
    assert_eq!(fail.outcome, Outcome::Fail);
    assert!(reported(&fail).contains(r#""status":"failed""#));
    // Exit 1, by itself or as the stop at the first error reached it.
    assert!(
        matches!(
            termination(&fail),
            Some(Termination::Exited {
                code: 1,
                by: EndedBy::Engine | EndedBy::Term,
                switch_failed: false,
            })
        ),
        "{:?}",
        termination(&fail)
    );
    // A signal nobody asked for.
    let crash = trial("crash");
    assert_eq!(crash.outcome, Outcome::Crash);
    assert_eq!(
        requests(&crash),
        [] as [engine::supervisor::evidence::Request; 0]
    );
    assert_eq!(
        termination(&crash),
        Some(Termination::Signalled {
            signal: 11,
            by: EndedBy::Engine,
            switch_failed: false,
        })
    );
    // Silence past the bound, then the watchdog's kill.
    let hang = trial("hang");
    assert_eq!(hang.outcome, Outcome::Hang);
    assert_eq!(requests(&hang), [Request::Watchdog]);
    assert_eq!(
        termination(&hang),
        Some(Termination::Signalled {
            signal: 9,
            by: EndedBy::Kill,
            switch_failed: false,
        })
    );
}

#[test]
fn a_pass_then_exit_2_is_no_pass() {
    let ran = trial("exit-2");
    assert_eq!(ran.outcome, Outcome::Crash);
    assert!(reported(&ran).contains(r#""status":"passed""#));
    assert_eq!(
        termination(&ran),
        Some(Termination::Exited {
            code: 2,
            by: EndedBy::Engine,
            switch_failed: false,
        })
    );
}

#[test]
fn under_a_load_pattern_a_trial_passes_with_its_pauses_and_a_missed_resume_is_the_guard_s_failure()
{
    let pass = trial_with("run", LoadPattern::RapidLoadAndIdle, "");
    assert_eq!(pass.outcome, Outcome::Pass, "{:#?}", pass.events);
    assert!(matches!(
        pass.evidence.first(),
        Some(Evidence::Started {
            pattern: Some(schedule),
            ..
        }) if schedule.idle == Duration::from_millis(500)
    ));
    let switches = |ran: &Ran, idle: bool| {
        ran.evidence
            .iter()
            .filter(|evidence| match evidence {
                Evidence::Idle { .. } => idle,
                Evidence::Load { .. } => !idle,
                _ => false,
            })
            .count()
    };
    assert!(switches(&pass, true) >= 2, "{:#?}", pass.evidence);
    assert!(switches(&pass, false) >= 2, "{:#?}", pass.evidence);
    // The resume at 1 s never comes: at the end of its window the guard kills the engine.
    let directory = tempfile::tempdir().must();
    let marker = directory.path().join("skipped");
    let missed = trial_with(
        "run",
        LoadPattern::RapidLoadAndIdle,
        &format!("--test-skip-resume '{}'", marker.display()),
    );
    assert!(marker.exists());
    assert_eq!(missed.outcome, Outcome::GuardFailed, "{:#?}", missed.events);
    assert!(matches!(
        termination(&missed),
        Some(Termination::Signalled {
            signal: 9,
            by: EndedBy::Kill,
            switch_failed: true,
        })
    ));
}
