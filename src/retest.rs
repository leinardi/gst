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

//! What "Retest Affected Cores…" offers for a past run on this machine (ui.md, "Result page"),
//! without GTK: hidden when the run has no affected core, else the retest `engine::retest` makes
//! ready, or why it cannot be made here, which the button's tooltip says.

use std::collections::BTreeSet;

use engine::{
    record::{RunInfo, RunPrivate},
    retest::{self, Here, Refusal, Retest},
    state::RunState,
    test::{CoreRef, Test},
};

use crate::machine_source::Facts;

/// What the button offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// No core is affected: the button is hidden.
    Hidden,
    /// The retest, ready.
    Ready(Box<Retest>),
    /// It cannot be made here: the button is insensitive, its tooltip says why.
    Refused(Refusal),
}

impl Offer {
    /// The offer of the run of `info`, replayed to `state`, with its `private.json`, on the
    /// machine of `facts`.
    pub(crate) fn of(
        info: &RunInfo,
        state: &RunState,
        private: Option<&RunPrivate>,
        facts: &Facts,
    ) -> Self {
        if state.affected_cores().is_empty() {
            return Self::Hidden;
        }
        let machine = private.and_then(|private| private.machine.as_deref());
        let here = Here {
            snapshot: &facts.snapshot,
            machine: facts.machine.as_deref(),
        };
        match retest::prepare(info, state, machine, &here) {
            Ok(ready) => Self::Ready(Box::new(ready)),
            Err(refusal) => Self::Refused(refusal),
        }
    }

    /// Whether the button shows.
    pub(crate) const fn visible(&self) -> bool {
        !matches!(self, Self::Hidden)
    }

    /// The button's tooltip: why it is insensitive, or none.
    pub(crate) fn tooltip(&self) -> Option<String> {
        match self {
            Self::Refused(refusal) => Some(crate::words::retest::refusal(refusal)),
            Self::Hidden | Self::Ready(_) => None,
        }
    }
}

/// `test` with every core of the machine of `facts` but `targets` to skip, the facts the start
/// plans the run on: skipping against another reading of the machine would let a core it no longer
/// lists be planned and tested.
///
/// # Errors
///
/// [`Refusal::TopologyChanged`] when a target is no longer a usable core of `facts`.
pub(crate) fn skipping_all_but(
    test: &Test,
    targets: &BTreeSet<CoreRef>,
    facts: &Facts,
) -> Result<Test, Refusal> {
    retest::with_skip(
        test,
        targets,
        &facts.snapshot.topology,
        &crate::start::mask(facts),
    )
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path, sync::Arc, time::Duration};

    use engine::{
        inventory::{CpuMask, Engine, Inventory},
        record::{self, Recorder},
        retest::{Match, Refusal},
        session::Planned,
        supervisor::{ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, Unit, UnitResult},
        test::{
            ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, CoreTime, InstructionSet, Kind,
            Length, Minutes, Options, Test,
        },
    };

    use super::*;
    use crate::{
        cli::run_args::{Caller, RunArgs},
        demo::{Machine, private},
        setup_model::Setup,
        start::{SafetySettings, StartInput},
    };

    fn facts(machine: Machine) -> Facts {
        let snapshot = machine.snapshot();
        Facts {
            mask: Some(all(&snapshot)),
            snapshot,
            inventory: Inventory::with(Path::new("/app/libexec"), Engine::ALL),
            machine: Some(private::machine_id(machine)),
        }
    }

    fn all(snapshot: &machine::Snapshot) -> CpuMask {
        CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect())
    }

    /// A Core by Core run on A with a workload that is not the default (AVX2, size Large, 2
    /// minutes on each core, alternating), whose fourth core failed: its record's directory.
    fn failed_run(runs: &Path) -> (std::path::PathBuf, CoreRef) {
        let machine = Machine::Desktop;
        let snapshot = machine.snapshot();
        let test = Test::new(
            Length::Minutes(Minutes::HOUR),
            Options::CoreByCore {
                size: ComputationSize::Large,
                instruction_set: InstructionSet::Avx2,
                cores: CoreByCoreOptions {
                    time_on_each_core: CoreTime::from_secs(120).expect("in range"),
                    order: CoreOrder::Alternating,
                    ..CoreByCoreOptions::default()
                },
            },
        )
        .expect("a valid test");
        let request = StartInput::test(test, SafetySettings::default()).request(1_000);
        let planned = Planned::new(
            &request,
            &snapshot,
            &Inventory::with(Path::new("/app/libexec"), Engine::ALL),
            &all(&snapshot),
        );
        let core = snapshot.topology.cores()[3].clone();
        let failed = CoreRef {
            package: core.package,
            core: core.id,
        };
        let cpu = core.cpus.iter().next().expect("a CPU");
        let mut recorder =
            Recorder::create(runs, &planned.info, &private::private(machine, &snapshot))
                .expect("the record");
        let mut second = 0;
        let mut event = |kind| {
            second += 1;
            RunEvent {
                generation: 1,
                at: Duration::from_secs(second),
                kind,
            }
        };
        for kind in [
            EventKind::Started,
            EventKind::TurnStarted {
                round: 0,
                core: failed,
                cpus: vec![cpu],
            },
            EventKind::Error(RunError {
                kind: ErrorKind::WrongResult,
                unit: Unit::Cpu(cpu),
                detail: ErrorDetail::None,
                output: None,
                temperature: None,
                clock_khz: None,
            }),
            EventKind::TurnEnded {
                round: 0,
                core: failed,
                cpus: vec![cpu],
                completed: false,
                load: None,
            },
            EventKind::Ended {
                unit: Unit::Cpu(cpu),
                result: UnitResult::Failed,
            },
            EventKind::Finished,
        ] {
            recorder.record(&event(kind));
        }
        let directory = recorder.directory().to_path_buf();
        recorder.finish(record::SAVE_BOUND).saved.expect("saved");
        (directory, failed)
    }

    /// What the window offers for the record in `directory` on the machine of `facts`.
    fn offer(directory: &Path, facts: &Facts) -> Offer {
        let loaded = record::load(directory).expect("loads");
        Offer::of(
            &loaded.info,
            &loaded.state,
            record::private(directory).as_ref(),
            facts,
        )
    }

    /// What `cautes run core-by-core --retest <id>` runs on the machine of `facts`.
    fn command_line(runs: &Path, id: &str, facts: &Facts) -> Result<Test, String> {
        let args: Vec<String> = ["core-by-core", "--retest", id]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut parsed = RunArgs::parse(&args, Caller::User).map_err(|error| error.to_string())?;
        parsed
            .resolve_retest(
                runs,
                &facts.snapshot,
                facts.machine.as_deref(),
                &crate::start::mask(facts),
            )
            .map_err(|error| error.to_string())?;
        parsed
            .test(Kind::CoreByCore)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn the_window_and_the_command_line_retest_the_same_cores_the_same_way() {
        let runs = tempfile::tempdir().expect("a temporary directory");
        let (directory, failed) = failed_run(runs.path());
        let id = directory
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name")
            .to_owned();
        let here = facts(Machine::Desktop);
        let Offer::Ready(retest) = offer(&directory, &here) else {
            panic!("A's run is retested on A");
        };
        assert_eq!(retest.matched, Match::Machine);
        assert_eq!(retest.targets, BTreeSet::from([failed]));
        let window = Setup::retest(&retest, Arc::new(here.clone()));
        let cli = command_line(runs.path(), &id, &here).expect("the command line retests it");
        assert_eq!(window.test(), &cli);
        let Options::CoreByCore {
            size,
            instruction_set,
            cores,
        } = cli.options()
        else {
            panic!("{cli:?}");
        };
        assert_eq!(
            (*size, *instruction_set, cores.time_on_each_core.secs()),
            (ComputationSize::Large, InstructionSet::Avx2, 120)
        );
        assert_eq!(cores.order, CoreOrder::InSequence);
        assert_eq!(cli.length(), Length::Rounds(engine::test::Rounds::ONE));
        assert_eq!(cores.skip.len(), here.snapshot.topology.cores().len() - 1);
        assert!(!cores.skip.contains(&failed));
        // Editing "Cores to Skip" makes the page an ordinary setup.
        let mut edited = window;
        assert!(edited.targets().is_some());
        edited
            .set_cores(CoreByCoreOptions {
                skip: BTreeSet::new(),
                ..edited.cores()
            })
            .expect("valid");
        assert!(edited.targets().is_none());
    }

    #[test]
    fn a_run_of_another_machine_is_refused_by_both() {
        let runs = tempfile::tempdir().expect("a temporary directory");
        let (directory, _) = failed_run(runs.path());
        let id = directory
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name")
            .to_owned();
        let elsewhere = facts(Machine::Workstation);
        assert_eq!(
            offer(&directory, &elsewhere),
            Offer::Refused(Refusal::OtherMachine)
        );
        assert_eq!(
            command_line(runs.path(), &id, &elsewhere),
            Err(crate::words::retest::refused(&id, &Refusal::OtherMachine))
        );
        // A run with no affected core offers nothing.
        assert!(!Offer::Hidden.visible());
    }

    #[test]
    fn a_retest_skips_every_core_the_run_is_planned_on_but_its_targets() {
        let runs = tempfile::tempdir().expect("a temporary directory");
        let (directory, failed) = failed_run(runs.path());
        let here = facts(Machine::Desktop);
        let Offer::Ready(retest) = offer(&directory, &here) else {
            panic!("A's run is retested on A");
        };
        // The facts the start plans on still list every core, even one the machine took offline
        // since they were read: each is skipped, so only the target is planned.
        let test =
            skipping_all_but(&retest.test, &retest.targets, &here).expect("the target is here");
        let Options::CoreByCore { cores, .. } = test.options() else {
            panic!("{test:?}");
        };
        for core in here.snapshot.topology.cores() {
            let core = CoreRef {
                package: core.package,
                core: core.id,
            };
            assert_eq!(cores.skip.contains(&core), core != failed, "{core:?}");
        }
        // A target the facts no longer list is refused rather than started.
        let gone = here
            .snapshot
            .topology
            .cores()
            .into_iter()
            .find(|core| core.package == failed.package && core.id == failed.core)
            .expect("the failed core")
            .cpus;
        let mut without = here.clone();
        without
            .snapshot
            .topology
            .cpus
            .retain(|cpu| !gone.contains(cpu.id));
        assert_eq!(
            skipping_all_but(&retest.test, &retest.targets, &without),
            Err(Refusal::TopologyChanged(failed))
        );
    }
}
