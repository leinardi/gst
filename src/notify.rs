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

//! The desktop notifications (ui.md, "Notifications"; architecture.md, "Desktop integration").
//!
//! Each kind has one stable GIO notification ID, so sending a kind replaces the one before it, in
//! this process or an earlier one. The run's identity ([`RunToken`]) and its record travel only in
//! the action targets: [`Notifications`] records, per kind, the run whose notification it sent
//! last, and an action withdraws a notification only when it is that run's.

use std::{cell::RefCell, collections::BTreeMap, fmt, rc::Rc};

use engine::{
    state::{ErrorEntry, RunState, Verdict},
    supervisor::ErrorDetail,
};
use gtk::{gio, glib, prelude::*};

use crate::{
    run::RunToken,
    run_view_model::{self, errors::short},
    words::{format::TemperatureUnit, notify as words, notify::AfterError},
};

/// The kinds of notification, each with its stable ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    /// "Cautes Keeps Testing".
    KeepsTesting,
    /// The run's first error.
    FirstError,
    /// The end of a run, a safety stop's too.
    End,
}

impl Kind {
    /// Every kind.
    pub(crate) const ALL: [Self; 3] = [Self::KeepsTesting, Self::FirstError, Self::End];

    /// Its stable GIO notification ID.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::KeepsTesting => "keeps-testing",
            Self::FirstError => "first-error",
            Self::End => "end",
        }
    }

    /// The kind of the stable ID `id`.
    fn of(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }
}

/// What a notification says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Notification {
    /// Its title.
    pub(crate) title: String,
    /// Its body.
    pub(crate) body: String,
    /// Whether it offers "Stop Test" beside "Show".
    pub(crate) stop_test: bool,
}

/// What an action of a notification names: its kind, its run and the run's record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// The kind of the notification.
    pub(crate) kind: Kind,
    /// The run it is about.
    pub(crate) token: RunToken,
    /// The name of the run's record, once it is saved.
    pub(crate) record: Option<String>,
}

impl fmt::Display for Target {
    /// `<kind>|<token>|<record>`, the record empty when there is none.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}|{}|{}",
            self.kind.id(),
            self.token,
            self.record.as_deref().unwrap_or_default()
        )
    }
}

impl Target {
    /// The target written as `text`; none for a text that is not one.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '|');
        let kind = Kind::of(parts.next()?)?;
        let token = parts.next()?.parse().ok()?;
        let record = parts.next()?;
        Some(Self {
            kind,
            token,
            record: (!record.is_empty()).then(|| record.to_owned()),
        })
    }
}

/// Where notifications go: the desktop, or a recording.
pub(crate) trait Notifier {
    /// Sends `notification` under `kind`'s ID, its actions naming `target`: it replaces the one
    /// before it of the same kind.
    fn send(&self, kind: Kind, notification: &Notification, target: &Target);

    /// Withdraws the notification of `kind`, if one is shown.
    fn withdraw(&self, kind: Kind);
}

/// The desktop's notifications, through `gio::Application::send_notification` (the portal in the
/// sandbox). Their buttons activate the application actions `app.show` and `app.stop-test`.
#[derive(Debug)]
pub(crate) struct Desktop(glib::WeakRef<gio::Application>);

impl Desktop {
    /// The notifications of `app`.
    pub(crate) fn new(app: &impl IsA<gio::Application>) -> Self {
        Self(app.upcast_ref::<gio::Application>().downgrade())
    }
}

impl Notifier for Desktop {
    fn send(&self, kind: Kind, notification: &Notification, target: &Target) {
        let Some(app) = self.0.upgrade() else {
            return;
        };
        let sent = gio::Notification::new(&notification.title);
        sent.set_body(Some(&notification.body));
        let target = target.to_string().to_variant();
        sent.set_default_action_and_target_value("app.show", Some(&target));
        sent.add_button_with_target_value(&words::show(), "app.show", Some(&target));
        if notification.stop_test {
            sent.add_button_with_target_value(&words::stop_test(), "app.stop-test", Some(&target));
        }
        app.send_notification(Some(kind.id()), &sent);
    }

    fn withdraw(&self, kind: Kind) {
        if let Some(app) = self.0.upgrade() {
            app.withdraw_notification(kind.id());
        }
    }
}

/// A notification a [`Recording`] holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recorded {
    /// What it says.
    pub(crate) notification: Notification,
    /// What its actions name.
    pub(crate) target: Target,
}

/// A notifier that keeps what it is sent, by stable ID, as the desktop does: for the tests and the
/// demo, which runs on a private bus with no notification server.
#[derive(Debug, Default)]
pub(crate) struct Recording {
    shown: RefCell<BTreeMap<Kind, Recorded>>,
    /// How many times each kind was sent.
    sent: RefCell<BTreeMap<Kind, usize>>,
}

impl Recording {
    /// The notification of `kind` shown now.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the checks; the demo's own from M7's task 4"
        )
    )]
    pub(crate) fn shown(&self, kind: Kind) -> Option<Recorded> {
        self.shown.borrow().get(&kind).cloned()
    }

    /// How many times `kind` was sent.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the checks; the demo's own from M7's task 4"
        )
    )]
    pub(crate) fn sent(&self, kind: Kind) -> usize {
        self.sent.borrow().get(&kind).copied().unwrap_or_default()
    }
}

impl Notifier for Recording {
    fn send(&self, kind: Kind, notification: &Notification, target: &Target) {
        self.shown.borrow_mut().insert(
            kind,
            Recorded {
                notification: notification.clone(),
                target: target.clone(),
            },
        );
        *self.sent.borrow_mut().entry(kind).or_default() += 1;
    }

    fn withdraw(&self, kind: Kind) {
        self.shown.borrow_mut().remove(&kind);
    }
}

/// Whose an action is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The run whose notification of that kind this process sent last.
    Current,
    /// Another run's: one this process has replaced or withdrawn, or one of an earlier process
    /// while this one has sent its own.
    Stale,
    /// An earlier process's, and this one has sent none of that kind: the notification shown is
    /// the one activated.
    Cold,
}

/// The notifications of one process: where they go, and the run each kind was last sent for.
pub(crate) struct Notifications {
    notifier: Rc<dyn Notifier>,
    /// The nonce of this process's runs.
    nonce: u64,
    /// Per kind, the notification sent last and what its actions name.
    sent: RefCell<BTreeMap<Kind, Recorded>>,
}

impl fmt::Debug for Notifications {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Notifications")
            .field("nonce", &self.nonce)
            .field("sent", &self.sent)
            .finish_non_exhaustive()
    }
}

impl Notifications {
    /// The notifications sent to `notifier` by the process whose runs have `nonce`.
    pub(crate) fn new(notifier: Rc<dyn Notifier>, nonce: u64) -> Self {
        Self {
            notifier,
            nonce,
            sent: RefCell::default(),
        }
    }

    /// Sends `notification` as `kind`, for `target`'s run.
    pub(crate) fn send(&self, kind: Kind, notification: Notification, target: Target) {
        self.notifier.send(kind, &notification, &target);
        self.sent.borrow_mut().insert(
            kind,
            Recorded {
                notification,
                target,
            },
        );
    }

    /// Withdraws the notification of `kind`.
    pub(crate) fn withdraw(&self, kind: Kind) {
        self.notifier.withdraw(kind);
        self.sent.borrow_mut().remove(&kind);
    }

    /// A new run starts: every kind is withdrawn, an earlier process's too.
    pub(crate) fn run_started(&self) {
        for kind in Kind::ALL {
            self.withdraw(kind);
        }
    }

    /// The run `token` is stopping: its notifications that offer "Stop Test" are sent again
    /// without it (rule 53).
    pub(crate) fn stopping(&self, token: RunToken) {
        let again: Vec<(Kind, Recorded)> = self
            .sent
            .borrow()
            .iter()
            .filter(|(_, sent)| sent.target.token == token && sent.notification.stop_test)
            .map(|(kind, sent)| (*kind, sent.clone()))
            .collect();
        for (kind, sent) in again {
            let notification = Notification {
                stop_test: false,
                ..sent.notification
            };
            self.send(kind, notification, sent.target);
        }
    }

    /// Whose the action naming `target` is.
    pub(crate) fn owner(&self, target: &Target) -> Owner {
        let owner = self
            .sent
            .borrow()
            .get(&target.kind)
            .map(|sent| sent.target.token);
        match owner {
            Some(token) if token == target.token => Owner::Current,
            None if target.token.nonce() != self.nonce => Owner::Cold,
            Some(_) | None => Owner::Stale,
        }
    }
}

/// "Cautes Keeps Testing" for the run titled `title`.
pub(crate) fn keeps_testing(title: &str) -> Notification {
    Notification {
        title: words::keeps_testing_title(),
        body: words::keeps_testing_body(title),
        stop_test: true,
    }
}

/// The notification of `entry`, the first error of the run in `state`, which `stops` at it or
/// not (ui.md 574, rule 34).
pub(crate) fn first_error(entry: &ErrorEntry, state: &RunState, stops: bool) -> Notification {
    let (title, after) = match &entry.error.detail {
        ErrorDetail::Memory(_) => (words::error_found(), AfterError::Memory),
        ErrorDetail::Kernel { .. } => (words::error_found(), AfterError::Kernel),
        ErrorDetail::None
        | ErrorDetail::Code(_)
        | ErrorDetail::Signal(_)
        | ErrorDetail::Exit(_)
        | ErrorDetail::Diagnostic { .. } => match entry.cpus.first() {
            Some(cpu) => {
                let core = state.setup().cores.get(cpu).map_or(*cpu, |core| core.core);
                (words::error_found_on_core(core), AfterError::Processor)
            }
            // An error of no CPU names no core, nor the cores it would find.
            None => (words::error_found(), AfterError::Kernel),
        },
    };
    let after = if stops { AfterError::Stops } else { after };
    Notification {
        title,
        body: words::first_error_body(&short(entry, state), after),
        stop_test: !stops,
    }
}

/// The preference that lets a run's end be notified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndPreference {
    /// "End of a Run".
    End,
    /// "Safety Stop".
    SafetyStop,
}

/// The notification of the end of the run titled `title` in `state`, with the preference that
/// lets it be sent: "End of a Run" for every verdict but Aborted, a failed run then aborted
/// included (rule 34); "Safety Stop" for an aborted one. None before the run is done, and for an
/// interrupted run, which a live run never is.
pub(crate) fn end(
    title: &str,
    state: &RunState,
    unit: TemperatureUnit,
) -> Option<(EndPreference, Notification)> {
    let outcome = state.outcome()?;
    let counts = state.counts();
    let (preference, heading) = match &outcome.verdict {
        Verdict::Passed => (EndPreference::End, words::passed()),
        Verdict::Stopped => (EndPreference::End, words::stopped()),
        Verdict::Failed => (
            EndPreference::End,
            words::failed(counts.processor + counts.memory + counts.kernel),
        ),
        Verdict::Aborted(reason) => (EndPreference::SafetyStop, words::aborted(*reason)),
        Verdict::Interrupted(_) => return None,
    };
    let sentence = run_view_model::verdict_sentence(state, unit)?;
    Some((
        preference,
        Notification {
            title: heading,
            body: words::end_body(title, &sentence),
            stop_test: false,
        },
    ))
}

#[cfg(test)]
mod tests;
