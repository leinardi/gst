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

//! The run view's header, verdict and steps strip as plain data (ui.md 1562 to 1793), built from
//! the run's state and outline without a display; `widgets::RunView` lays it out.

use std::time::Duration;

use engine::{
    state::{Layout, Outcome, Phase, RunState, StepState, Then, Verdict},
    test::Kind,
};
use jiff::{Timestamp, ZonedDateTime};

use crate::{
    run::Outline,
    words::{
        format::TemperatureUnit,
        interrupted,
        run::{
            Glyph, Tone,
            header::{self, Position, Remaining, Status, Tally},
            steps, verdict,
        },
    },
};

/// The action part of the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// "Stop", while live and not stopping (also while preparing).
    Stop,
    /// The spinner and the disabled "Stopping…".
    Stopping,
}

/// The run header card of a live run (ui.md 1635 to 1668).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Header {
    /// The run's title.
    pub(crate) title: String,
    /// The caption: the step of a sequence, or the test's summary.
    pub(crate) caption: String,
    /// The pill's word, glyph and tone.
    pub(crate) pill: (String, Glyph, Tone),
    /// The status sentence.
    pub(crate) sentence: String,
    /// "{elapsed} elapsed".
    pub(crate) elapsed: String,
    /// The right part of the progress line.
    pub(crate) remaining: String,
    /// How full the bar is, from 0 to 1; none for a run until stopped, which has no bar.
    pub(crate) fraction: Option<f64>,
    /// Stop, or stopping.
    pub(crate) action: Action,
}

/// The verdict card of a finished run (ui.md 1694 to 1752).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VerdictCard {
    /// The badge's glyph and tone.
    pub(crate) badge: (Glyph, Tone),
    /// "{run title} · {detail} · {start} · ran {duration}".
    pub(crate) caption: String,
    /// "Passed", "Aborted: …".
    pub(crate) title: String,
    /// The sentence.
    pub(crate) sentence: String,
    /// The dimmed note.
    pub(crate) note: String,
    /// Whether the card offers "Save Support Report…": an aborted run's does.
    pub(crate) report: bool,
}

/// One pill of the steps strip (ui.md 1769 to 1792).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepPill {
    /// "2 · Core by Core", or "3 · Processor Diagnostic · Skipped".
    pub(crate) label: String,
    /// The step's summary, or why it was skipped.
    pub(crate) tooltip: String,
    /// Its glyph, tone and accent outline.
    pub(crate) look: steps::Look,
    /// Whether it was skipped: its label is dimmed, of normal weight.
    pub(crate) skipped: bool,
}

/// The errors of `state`, as the sentences count them.
pub(crate) fn tally(state: &RunState) -> Tally {
    let counts = state.counts();
    Tally {
        processor: counts.processor,
        cores: state.failed_cores().len() as u64,
        memory: counts.memory,
        kernel: counts.kernel,
    }
}

/// The time into the run the header shows: the snapshot's, which advances every second, until
/// the run stops; then the state's, which no longer advances.
pub(crate) fn elapsed(state: &RunState, snapshot: Duration) -> Duration {
    match state.phase() {
        Phase::Preparing | Phase::Running => state.elapsed().max(snapshot),
        Phase::Stopping | Phase::Done => state.elapsed(),
    }
}

/// The header of a live run titled `title`, `elapsed` into it; none once it is done.
pub(crate) fn header(
    title: &str,
    state: &RunState,
    outline: &Outline,
    elapsed: Duration,
) -> Option<Header> {
    let step = state.step().unwrap_or(0);
    let kind = state
        .setup()
        .steps
        .get(step)
        .map_or(Kind::AllCores, |step| step.kind);
    let preparing = state
        .preparing()
        .map_or((0, 0), |(taken, size)| (size, taken));
    let status = Status::of(state.phase(), tally(state), kind, elapsed, preparing)?;
    let outlined = outline.steps.get(step);
    let caption = if outline.sequence {
        header::step_caption(
            step + 1,
            outline.steps.len(),
            outlined.map_or("", |step| step.title.as_str()),
        )
    } else {
        outlined
            .map(|step| step.summary.clone())
            .unwrap_or_default()
    };
    let (remaining, fraction) = progress(outline, outlined, elapsed);
    let (glyph, tone) = status.look();
    Some(Header {
        title: title.to_owned(),
        caption,
        pill: (status.pill(), glyph, tone),
        sentence: status.sentence(),
        elapsed: header::elapsed(elapsed),
        remaining: header::remaining(position(state, step), remaining),
        fraction,
        action: if state.phase() == Phase::Stopping {
            Action::Stopping
        } else {
            Action::Stop
        },
    })
}

/// What is left and how full the bar is: against the maximum of a Cooling test, against the
/// expected time of the whole run, or no bar for a run until stopped.
fn progress(
    outline: &Outline,
    step: Option<&crate::run::StepOutline>,
    elapsed: Duration,
) -> (Remaining, Option<f64>) {
    let fraction =
        |total: Duration| Some((elapsed.as_secs_f64() / total.as_secs_f64().max(1.0)).min(1.0));
    let expected = outline.expected();
    match (step.and_then(|step| step.cooling_maximum), expected) {
        (Some(maximum), _) => (
            Remaining::Cooling {
                maximum: maximum.as_secs().div_ceil(60),
            },
            fraction(expected.unwrap_or(maximum)),
        ),
        (None, Some(total)) => (
            Remaining::Left(total.saturating_sub(elapsed)),
            fraction(total),
        ),
        (None, None) => (Remaining::UntilStopped, None),
    }
}

/// Where the run is: a Core by Core turn, or a memory round.
fn position(state: &RunState, step: usize) -> Option<Position> {
    match state.setup().steps.get(step)?.layout.as_ref()? {
        Layout::CoreByCore { turns, rounds, .. } => state.turn().map(|turn| Position::Turn {
            core: turn.core.core,
            turn: turn.index as u64 + 1,
            turns: turns.len() as u64,
            round: rounds
                .filter(|rounds| *rounds > 1)
                .map(|rounds| (turn.round + 1, rounds)),
        }),
        Layout::Memory { rounds, .. } => {
            let round = state.memory()?.round?;
            Some(Position::Round {
                round: round + 1,
                of: *rounds,
            })
        }
        Layout::Selected { .. } => None,
    }
}

/// The verdict card of a run titled `title` once it is done, its caption dated against `now`.
pub(crate) fn verdict_card(
    title: &str,
    state: &RunState,
    outline: &Outline,
    unit: TemperatureUnit,
    now: &ZonedDateTime,
) -> Option<VerdictCard> {
    let outcome = state.outcome()?;
    let tally = tally(state);
    let detail = if outline.sequence {
        verdict::steps_detail(outline.steps.len())
    } else {
        outline
            .steps
            .first()
            .map(|step| step.summary.clone())
            .unwrap_or_default()
    };
    let started = i64::try_from(outline.started_unix_ms)
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH);
    Some(VerdictCard {
        badge: verdict::look(&outcome.verdict),
        caption: verdict::caption(title, &detail, started, now, outcome.duration),
        title: verdict::title(&outcome.verdict),
        sentence: verdict_sentence(state, unit)?,
        note: verdict::note(&outcome.verdict, tally.memory > 0),
        report: matches!(outcome.verdict, Verdict::Aborted(_)),
    })
}

/// The verdict's sentence of a run once it is done, its temperatures in `unit`: the card's and the
/// end notification's.
pub(crate) fn verdict_sentence(state: &RunState, unit: TemperatureUnit) -> Option<String> {
    let outcome = state.outcome()?;
    let cores: Vec<_> = state
        .failed_cores()
        .into_iter()
        .map(|(core, kind)| (core.core, kind))
        .collect();
    let place = interruption(outcome).and_then(|cut| interrupted::place_in(state.setup(), cut));
    let facts = verdict::Facts {
        tally: tally(state),
        cores: &cores,
        place: place.as_ref(),
        unit,
    };
    Some(verdict::sentence(outcome, &facts))
}

/// The interruption a run ended with, as its verdict or after an error.
fn interruption(outcome: &Outcome) -> Option<&engine::state::Interruption> {
    match (&outcome.verdict, &outcome.then) {
        (Verdict::Interrupted(cut), _) | (_, Some(Then::Interrupted(cut))) => Some(cut),
        (
            Verdict::Passed | Verdict::Failed | Verdict::Stopped | Verdict::Aborted(_),
            None | Some(Then::Stopped { .. } | Then::Aborted(_) | Then::FirstError { .. }),
        ) => None,
    }
}

/// The pills of the steps strip; none for a run of one step.
pub(crate) fn step_pills(state: &RunState, outline: &Outline) -> Vec<StepPill> {
    let states = state.steps();
    if states.len() < 2 {
        return Vec::new();
    }
    let live = state.phase() != Phase::Done;
    let current = state.step();
    let errors = state.step_errors();
    states
        .iter()
        .enumerate()
        .map(|(index, step_state)| {
            let title = outline.steps.get(index).map_or_else(
                || {
                    state
                        .setup()
                        .steps
                        .get(index)
                        .map(|step| crate::words::kinds::title(step.kind))
                        .unwrap_or_default()
                },
                |step| step.title.clone(),
            );
            let error = errors.get(index).is_some_and(|errors| *errors > 0);
            let look = steps::look(step_state, error, current == Some(index), live);
            let skipped = *step_state == StepState::Skipped;
            StepPill {
                label: if skipped {
                    steps::skipped_label(index + 1, &title)
                } else {
                    steps::label(index + 1, &title)
                },
                tooltip: if skipped {
                    steps::skipped_tooltip()
                } else {
                    outline
                        .steps
                        .get(index)
                        .map(|step| step.summary.clone())
                        .unwrap_or_default()
                },
                look,
                skipped,
            }
        })
        .collect()
}

/// What the run view shows of a finished run.
#[derive(Debug)]
pub(crate) struct Finished {
    /// The header.
    pub(crate) header: Option<Header>,
    /// The steps strip.
    pub(crate) pills: Vec<StepPill>,
    /// The verdict card.
    pub(crate) verdict: Option<VerdictCard>,
    /// The CPU map, on its machine.
    pub(crate) map: Option<(std::sync::Arc<map::MapFrame>, map::MapView)>,
    /// The package card.
    pub(crate) package: Option<cards::PackageCard>,
    /// The memory card.
    pub(crate) memory: Option<cards::MemoryCard>,
    /// The pinned sensors.
    pub(crate) pinned: Option<cards::Pinned>,
    /// The graph.
    pub(crate) graph: Option<graph::GraphInput>,
    /// The cooling result card.
    pub(crate) cooling: Option<result::CoolingCard>,
    /// The sections.
    pub(crate) sections: Option<result::Sections>,
    /// The errors.
    pub(crate) errors: errors::Errors,
    /// The events.
    pub(crate) events: events::Events,
}

/// What [`finished`] makes the view of.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FinishedInput<'run> {
    /// The run's title.
    pub(crate) title: &'run str,
    /// Its state, done.
    pub(crate) state: &'run RunState,
    /// Its outline.
    pub(crate) outline: &'run Outline,
    /// What the reducer kept.
    pub(crate) snapshot: &'run crate::run::Snapshot,
    /// The value the CPU map shows.
    pub(crate) chosen: crate::words::run::map::Value,
    /// The temperature unit.
    pub(crate) unit: TemperatureUnit,
    /// The user's names of the sensors (rule 5).
    pub(crate) names: &'run crate::sensor_settings::SensorSettings,
    /// Now, for the date of the verdict's caption.
    pub(crate) now: &'run ZonedDateTime,
}

/// The run view of a finished run: a past run's page shows it, and the tests compare a live run's
/// with what its record reads back to.
pub(crate) fn finished(input: &FinishedInput<'_>) -> Finished {
    let FinishedInput {
        title,
        state,
        outline,
        snapshot,
        chosen,
        unit,
        names,
        now,
    } = *input;
    let ranks = state
        .step()
        .and_then(|step| outline.steps.get(step))
        .and_then(|step| step.ranks.as_ref());
    let map = outline.map.as_ref().map(|frame| {
        let view = map::map_view(
            frame,
            &map::MapInput {
                state,
                snapshot,
                ranks,
                chosen,
                unit,
            },
        );
        (std::sync::Arc::clone(frame), view)
    });
    let mut finished = Finished {
        header: header(title, state, outline, elapsed(state, snapshot.elapsed)),
        pills: step_pills(state, outline),
        verdict: verdict_card(title, state, outline, unit, now),
        map,
        package: None,
        memory: None,
        pinned: None,
        graph: None,
        cooling: None,
        sections: None,
        errors: errors::errors(&errors::ErrorsInput {
            state,
            outline,
            unit,
        }),
        events: events::events(state, outline, title),
    };
    let cards_frame = outline.cards.as_ref().map(|frame| frame.named(names));
    if let Some(result_frame) = outline.result.as_ref() {
        let result_frame = result_frame.named(names);
        finished.cooling = cards_frame.as_ref().and_then(|cards| {
            result::cooling_card(&result::CoolingInput {
                frame: &result_frame,
                cards,
                snapshot,
                unit,
            })
        });
        finished.sections = Some(result::sections(
            &result_frame,
            cards_frame.as_ref(),
            snapshot,
            unit,
        ));
    }
    let (Some(frame), Some(map_frame)) = (cards_frame, outline.map.as_ref()) else {
        return finished;
    };
    let memory_bytes = state
        .step()
        .or_else(|| state.steps().len().checked_sub(1))
        .and_then(|step| outline.steps.get(step))
        .and_then(|step| step.memory_bytes);
    let cards_input = cards::CardsInput {
        state,
        snapshot,
        memory_bytes,
        unit,
    };
    finished.package = Some(cards::package_card(&frame, map_frame, &cards_input));
    finished.memory = cards::memory_card(&frame, &cards_input);
    finished.pinned = Some(cards::pinned(&frame, &cards_input, true));
    let graph_frame = std::sync::Arc::new(graph::GraphFrame::new(&frame, map_frame));
    finished.graph = Some(graph::graph_input(&graph_frame, state, snapshot, unit));
    finished
}

/// Everything the run view shows of a finished run, each part's debug form by name, with each
/// value the CPU map can show: the tests compare a live run's with what its record reads back to.
#[cfg(test)]
pub(crate) fn finished_view(
    title: &str,
    state: &RunState,
    outline: &Outline,
    snapshot: &crate::run::Snapshot,
    now: &ZonedDateTime,
) -> Vec<(&'static str, String)> {
    use crate::words::run::map::Value;
    let names = crate::sensor_settings::SensorSettings::default();
    let mut parts = Vec::new();
    for chosen in [
        Value::Clock,
        Value::Temperature,
        Value::SelfTests,
        Value::Load,
    ] {
        let shown = finished(&FinishedInput {
            title,
            state,
            outline,
            snapshot,
            chosen,
            unit: TemperatureUnit::default(),
            names: &names,
            now,
        });
        parts.push(("map", format!("{:#?}", shown.map)));
        if chosen != Value::Clock {
            continue;
        }
        parts.extend([
            ("header", format!("{:#?}", shown.header)),
            ("pills", format!("{:#?}", shown.pills)),
            ("verdict", format!("{:#?}", shown.verdict)),
            ("package", format!("{:#?}", shown.package)),
            ("memory", format!("{:#?}", shown.memory)),
            ("pinned", format!("{:#?}", shown.pinned)),
            ("graph", format!("{:#?}", shown.graph)),
            ("cooling", format!("{:#?}", shown.cooling)),
            ("sections", format!("{:#?}", shown.sections)),
            ("errors", format!("{:#?}", shown.errors)),
            ("events", format!("{:#?}", shown.events)),
        ]);
    }
    parts
}

pub(crate) mod cards;
pub(crate) mod errors;
pub(crate) mod events;
pub(crate) mod graph;
pub(crate) mod map;
pub(crate) mod result;
pub(crate) mod share;
#[cfg(test)]
mod tests;
