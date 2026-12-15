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
use std::{path::Path, sync::Arc, time::Duration};

use engine::{
    inventory::{Engine, Inventory},
    sequence::file,
    test::{Length, Rounds},
};
use tempfile::TempDir;

use super::*;
use crate::{
    demo::Machine, machine_source::Facts, sequences::Stored, setup_model::Mode,
    test_view_model::SequenceId,
};

fn facts(machine: Machine) -> Arc<Facts> {
    Arc::new(Facts {
        snapshot: machine.snapshot(),
        inventory: Inventory::with(Path::new("/app/libexec"), Engine::ALL),
        mask: None,
        machine: Some(crate::demo::private::machine_id(machine)),
    })
}

fn others() -> Vec<String> {
    [
        "Quick Check",
        "Overnight",
        "Undervolt Check",
        "Soak",
        "Soak (2)",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// "Curve Tuning" of the demo, the user's own, on `machine`.
fn tuning(machine: Machine) -> Editor {
    Editor::new(
        Some("curve-tuning.toml".into()),
        crate::demo::seed::curve_tuning().expect("a valid sequence"),
        others(),
        facts(machine),
    )
}

fn kinds(editor: &Editor) -> Vec<Kind> {
    editor.sequence().steps().iter().map(Test::kind).collect()
}

fn until_stopped(kind: Kind) -> Test {
    Test::default_for(kind)
        .with_length(Length::UntilStopped)
        .expect("until stopped")
}

#[test]
fn the_steps_and_the_total_on_a() {
    let editor = tuning(Machine::Desktop);
    assert_eq!(editor.title(), "Curve Tuning");
    let steps = editor.steps();
    let titles: Vec<&str> = steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Core by Core", "All Cores", "Processor Diagnostic"]
    );
    assert!(steps.iter().all(|step| step.available));
    assert!(
        steps[0]
            .caption
            .starts_with("1 round, 2 min per core · about ")
    );
    assert_eq!(steps[1].caption, "15 minutes · about 15 min");
    assert!(editor.total().ends_with(" in all, 2 times through."));
    assert!(editor.runs_anything());
}

#[test]
fn an_unavailable_step_is_skipped_and_left_out_of_the_estimate() {
    // Rule 18, on E: the Processor Diagnostic cannot run in a virtual machine.
    let editor = tuning(Machine::Virtual);
    let steps = editor.steps();
    assert!(steps[0].available && steps[1].available);
    assert!(!steps[2].available);
    assert_eq!(steps[2].caption, "Not available on this machine: skipped");
    assert!(!editor.available(Kind::ProcessorDiagnostic));
    assert!(editor.available(Kind::AllCores));
    let estimate = editor.estimate();
    assert_eq!(estimate.skipped, 1);
    let once: Duration = editor.sequence().steps()[..2]
        .iter()
        .map(|test| estimate::estimate(&editor.plan(test).expect("available")).expect("an end"))
        .sum();
    assert_eq!(estimate.total, Some(once * 2));
    assert!(
        editor
            .total()
            .ends_with(" in all, 2 times through. One step is skipped on this machine.")
    );
    assert!(editor.runs_anything());

    let mut alone = tuning(Machine::Virtual);
    alone.remove(0).expect("removed");
    alone.remove(0).expect("removed");
    assert!(!alone.runs_anything(), "no step can run: no Start");
    assert_eq!(
        alone.total(),
        "No step of this sequence can run on this machine."
    );
}

#[test]
fn steps_move_by_the_menu_and_by_dropping() {
    use Kind::{AllCores, CoreByCore, ProcessorDiagnostic};
    let mut editor = tuning(Machine::Desktop);
    editor.move_step(0, 1).expect("Move Down");
    assert_eq!(kinds(&editor), [AllCores, CoreByCore, ProcessorDiagnostic]);
    editor.move_step(1, 0).expect("Move Up");
    assert_eq!(kinds(&editor), [CoreByCore, AllCores, ProcessorDiagnostic]);
    // Dropped in front of the step at 2: it lands at 1.
    assert_eq!(editor.drop_step(0, 2), Ok(1));
    assert_eq!(kinds(&editor), [AllCores, CoreByCore, ProcessorDiagnostic]);
    // Past the last step: it goes last.
    assert_eq!(editor.drop_step(0, 3), Ok(2));
    assert_eq!(kinds(&editor), [CoreByCore, ProcessorDiagnostic, AllCores]);
    // Upwards, in front of the first.
    assert_eq!(editor.drop_step(2, 0), Ok(0));
    assert_eq!(kinds(&editor), [AllCores, CoreByCore, ProcessorDiagnostic]);
    // On itself: nothing moves.
    assert_eq!(editor.drop_step(1, 1), Ok(1));
    assert_eq!(editor.drop_step(1, 2), Ok(1));
    assert_eq!(kinds(&editor), [AllCores, CoreByCore, ProcessorDiagnostic]);
    assert!(editor.drop_step(0, 4).is_err());
    assert!(editor.move_step(3, 0).is_err());
}

#[test]
fn steps_are_added_and_removed_but_one_stays() {
    let mut editor = tuning(Machine::Desktop);
    editor.add(Kind::Memory).expect("added");
    assert_eq!(
        editor.sequence().steps().last(),
        Some(&Test::default_for(Kind::Memory))
    );
    editor.remove(1).expect("removed");
    assert_eq!(
        kinds(&editor),
        [Kind::CoreByCore, Kind::ProcessorDiagnostic, Kind::Memory]
    );
    editor.remove(0).expect("removed");
    editor.remove(0).expect("removed");
    assert_eq!(
        editor.remove(0),
        Err(EditError::Sequence(SequenceError::NoSteps))
    );
    assert_eq!(kinds(&editor), [Kind::Memory]);
}

#[test]
fn only_the_last_step_runs_until_stopped() {
    // Rule 17.
    let mut editor = tuning(Machine::Desktop);
    editor
        .replace(2, until_stopped(Kind::AllCores))
        .expect("replaced");
    assert!(editor.sequence().steps()[2].runs_until_stopped());
    assert_eq!(
        editor.total(),
        "Runs until stopped: the last step has no end."
    );
    // A step appended after it: it gets an end.
    editor.add(Kind::Memory).expect("added");
    assert!(!editor.sequence().steps()[2].runs_until_stopped());
    // Moved from last to first: it gets an end too.
    editor
        .replace(3, until_stopped(Kind::Memory))
        .expect("replaced");
    editor.drop_step(3, 0).expect("dropped");
    assert!(
        editor
            .sequence()
            .steps()
            .iter()
            .all(|step| !step.runs_until_stopped())
    );
    // Stored into a step that is not last: it gets an end.
    editor
        .replace(0, until_stopped(Kind::Memory))
        .expect("replaced");
    assert!(!editor.sequence().steps()[0].runs_until_stopped());
    // The page of a step knows whether it is the last.
    let first = editor.step_setup(0).expect("a step");
    assert_eq!(first.mode(), Mode::Step { last: false });
    let last = editor.step_setup(3).expect("a step");
    assert_eq!(last.mode(), Mode::Step { last: true });
    assert!(editor.step_setup(4).is_none());
}

#[test]
fn a_step_appended_after_a_run_until_stopped_gives_back_its_rounds() {
    // Rule 17: Memory set to 8 rounds, then until stopped, keeps the 8 rounds for when a step is
    // appended after it.
    let mut editor = tuning(Machine::Desktop);
    let eight = Test::default_for(Kind::Memory)
        .with_length(Length::Rounds(Rounds::new(8).expect("8")))
        .expect("8 rounds");
    editor
        .replace(
            2,
            eight
                .with_length(Length::UntilStopped)
                .expect("until stopped"),
        )
        .expect("replaced");
    editor.add(Kind::AllCores).expect("added");
    assert_eq!(
        editor.sequence().steps()[2].length(),
        Length::Rounds(Rounds::new(8).expect("8"))
    );
}

#[test]
fn add_step_offers_nothing_at_the_most_steps() {
    let mut editor = tuning(Machine::Desktop);
    assert!(editor.can_add(Kind::Memory));
    while editor.sequence().steps().len() < engine::sequence::MAX_STEPS {
        editor.add(Kind::Memory).expect("added");
    }
    assert!(!editor.can_add(Kind::Memory));
    assert!(editor.add(Kind::Memory).is_err());
    let virtual_machine = tuning(Machine::Virtual);
    assert!(!virtual_machine.can_add(Kind::ProcessorDiagnostic));
}

#[test]
fn a_name_is_settled_when_the_page_is_left() {
    // Rule 19.
    let mut editor = tuning(Machine::Desktop);
    assert!(editor.set_name("Soak"), "a name is taken at once");
    assert_eq!(editor.sequence().name(), "Soak");
    assert_eq!(editor.title(), "Soak");
    assert!(editor.settle_name());
    assert_eq!(editor.sequence().name(), "Soak (3)");
    assert_eq!(editor.typed_name(), "Soak (3)");
    assert!(!editor.settle_name(), "settled once");

    // An empty name goes back to the one the page opened with.
    assert!(!editor.set_name("   "), "a blank name waits");
    assert_eq!(editor.sequence().name(), "Soak (3)");
    assert!(editor.settle_name());
    assert_eq!(editor.sequence().name(), "Curve Tuning");

    // A built-in name counts too, as it is shown.
    assert!(editor.set_name("Quick Check"));
    editor.settle_name();
    assert_eq!(editor.sequence().name(), "Quick Check (2)");

    // A name beyond the longest is cut.
    let long = "y".repeat(MAX_NAME_CHARS + 10);
    assert!(editor.set_name(&long));
    assert_eq!(editor.sequence().name().chars().count(), MAX_NAME_CHARS);
}

#[test]
fn repeat_and_failure_are_edited() {
    let mut editor = tuning(Machine::Desktop);
    editor.set_repeat(1).expect("once");
    assert_eq!(editor.sequence().repeat(), Repeat::ONCE);
    assert!(editor.set_repeat(51).is_err());
    assert!(editor.set_repeat(0).is_err());
    editor.set_on_failure(OnFailure::GoOn).expect("set");
    assert_eq!(editor.sequence().on_failure(), OnFailure::GoOn);
}

#[test]
fn a_built_in_sequence_is_never_changed() {
    let mut editor = Editor::new(
        Some("ignored.toml".into()),
        Sequence::overnight(),
        others(),
        facts(Machine::Desktop),
    );
    assert!(!editor.editable());
    assert!(editor.file().is_none());
    let before = editor.sequence().clone();
    assert_eq!(editor.add(Kind::Memory), Err(EditError::BuiltIn));
    assert_eq!(editor.remove(0), Err(EditError::BuiltIn));
    assert_eq!(editor.move_step(0, 1), Err(EditError::BuiltIn));
    assert_eq!(editor.set_repeat(3), Err(EditError::BuiltIn));
    assert!(!editor.set_name("Mine"));
    assert!(!editor.settle_name());
    assert_eq!(editor.sequence(), &before);
    assert_eq!(editor.title(), "Overnight");
    assert_eq!(editor.steps().len(), 4);
}

#[test]
fn a_page_opens_among_the_other_sequences() {
    let stored = [
        Stored {
            file: "a.toml".into(),
            sequence: crate::demo::seed::curve_tuning().expect("a valid sequence"),
        },
        Stored {
            file: "b.toml".into(),
            sequence: Sequence::quick_check()
                .duplicate("Soak")
                .expect("a valid sequence"),
        },
    ];
    let mut mine = Editor::open(
        &SequenceId::File("a.toml".into()),
        &stored,
        facts(Machine::Desktop),
    )
    .expect("the user's own");
    assert_eq!(mine.file(), Some(Path::new("a.toml")));
    assert_eq!(mine.title(), "Curve Tuning");
    mine.set_name("Overnight");
    mine.settle_name();
    assert_eq!(
        mine.sequence().name(),
        "Overnight (2)",
        "a built-in name is taken"
    );
    mine.set_name("Undervolt Check");
    mine.settle_name();
    assert_eq!(
        mine.sequence().name(),
        "Undervolt Check (2)",
        "M7.5's built-in name is taken too"
    );
    mine.set_name("Soak");
    mine.settle_name();
    assert_eq!(mine.sequence().name(), "Soak (2)");
    mine.set_name("Curve Tuning");
    assert!(!mine.settle_name(), "its own name is free");

    let built_in = Editor::open(
        &SequenceId::BuiltIn(engine::sequence::BuiltIn::Overnight),
        &stored,
        facts(Machine::Desktop),
    )
    .expect("a built-in sequence");
    assert!(!built_in.editable());
    assert_eq!(built_in.sequence(), &Sequence::overnight());
    let undervolt = Editor::open(
        &SequenceId::BuiltIn(engine::sequence::BuiltIn::UndervoltCheck),
        &stored,
        facts(Machine::Desktop),
    )
    .expect("a built-in sequence");
    assert!(!undervolt.editable());
    assert_eq!(undervolt.sequence(), &Sequence::undervolt_check());
    assert!(
        Editor::open(
            &SequenceId::File("gone.toml".into()),
            &stored,
            facts(Machine::Desktop)
        )
        .is_none()
    );
}

#[test]
fn an_edited_sequence_survives_a_save_and_a_load() {
    let dir = TempDir::new().expect("a temporary directory");
    let path = dir.path().join("curve-tuning.toml");
    let mut editor = tuning(Machine::Desktop);
    editor.add(Kind::Cooling).expect("added");
    editor.drop_step(3, 0).expect("dropped");
    editor.remove(2).expect("removed");
    editor
        .replace(
            2,
            Test::default_for(Kind::Memory)
                .with_length(Length::Rounds(Rounds::new(3).expect("3")))
                .expect("3 rounds"),
        )
        .expect("replaced");
    editor.set_name("Tuned");
    editor.set_repeat(5).expect("5");
    editor.set_on_failure(OnFailure::GoOn).expect("set");
    file::save(&path, editor.sequence()).expect("saved");
    assert_eq!(&file::load(&path).expect("loaded"), editor.sequence());
}
