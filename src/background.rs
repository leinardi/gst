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

//! Closing the window and quitting (ui.md, "Closing the window and quitting"; rules 54 to 56):
//! what a close does, decided from the preference, the desktop and the run, and the close
//! attempts that ask the Background portal (architecture.md, "Desktop integration"). Pure: the
//! application turns the [`Effect`]s into windows, alerts and portal requests.

use crate::run::RunToken;

/// What the desktop said about running in the background.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Background {
    /// Not asked: no reply yet, in this close attempt or in the process.
    #[default]
    Unasked,
    /// A request is in flight.
    Pending,
    /// The background right is granted.
    Allowed,
    /// The request was cancelled by the user, or the right refused.
    Denied,
    /// The request failed, or got no answer by Cautes's deadline.
    Failed,
    /// Confirmed that nothing watches Cautes in the background: it is not sandboxed, or the portal
    /// has no Background interface.
    Unsupported,
}

/// What the desktop offers, as a close needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Desktop {
    /// Whether a tray shows Cautes's icon: its item is registered.
    pub(crate) tray: bool,
    /// The background right: the reply of the close attempt, or the last reply for the subtitle
    /// of Preferences.
    pub(crate) background: Background,
}

/// "Closing the Window During a Test".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ClosePreference {
    /// "Keep testing in the background", the default.
    #[default]
    KeepTesting,
    /// "Ask".
    Ask,
    /// "Stop the test".
    Stop,
}

/// Whether a run is live (preparing, running or stopping) when the window is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    /// No run is live.
    Idle,
    /// A run is live.
    Live,
}

/// The body of the alert "A Test Is Running".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AskBody {
    /// "Closing the window ends the test unless Cautes keeps it running in the background."
    Choose,
    /// The desktop has no tray.
    NoTray,
    /// The desktop does not allow Cautes to run in the background.
    NotAllowed,
    /// Cautes is still asking the desktop.
    Pending,
    /// Cautes could not find out.
    Failed,
}

/// What a close does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Close {
    /// The window hides, the run goes on and "Cautes Keeps Testing" is sent (rule 54).
    Hide,
    /// The window hides with no run, and Cautes stays in the tray (rule 55).
    HideIdle,
    /// Cautes quits.
    Quit,
    /// The run stops as "the window was closed", then Cautes quits once it has ended.
    StopAndQuit,
    /// The alert "A Test Is Running", with "Keep Testing in the Background" or without.
    Ask {
        /// Its body.
        body: AskBody,
        /// Whether it offers "Keep Testing in the Background".
        offer_background: bool,
    },
    /// The close attempt sends its request first; the window stays shown.
    Request,
    /// The close attempt's request is in flight; the window stays shown.
    Wait,
}

/// What a close does with `preference` on `desktop` (the background being the close attempt's
/// reply so far) while a run is `run`: ui.md's rules in their order, and a sandboxed Cautes hiding
/// only on a grant.
pub(crate) const fn close(preference: ClosePreference, desktop: Desktop, run: Run) -> Close {
    match run {
        Run::Live => match preference {
            ClosePreference::Stop => Close::StopAndQuit,
            ClosePreference::Ask if desktop.tray => Close::Ask {
                body: AskBody::Choose,
                offer_background: true,
            },
            ClosePreference::Ask | ClosePreference::KeepTesting => keep_testing(desktop),
        },
        Run::Idle => {
            if !desktop.tray {
                return Close::Quit;
            }
            match desktop.background {
                Background::Unasked => Close::Request,
                Background::Pending => Close::Wait,
                Background::Allowed | Background::Unsupported => Close::HideIdle,
                Background::Denied | Background::Failed => Close::Quit,
            }
        }
    }
}

/// What keeping a live run in the background comes to on `desktop`: the preference "Keep testing
/// in the background", and "Keep Testing in the Background" chosen in the alert.
const fn keep_testing(desktop: Desktop) -> Close {
    if !desktop.tray {
        // With neither a tray nor the right, the alert names the missing right (ui.md 4195).
        return refused(match desktop.background {
            Background::Denied => AskBody::NotAllowed,
            Background::Unasked
            | Background::Pending
            | Background::Allowed
            | Background::Failed
            | Background::Unsupported => AskBody::NoTray,
        });
    }
    match desktop.background {
        Background::Unasked => Close::Request,
        Background::Pending => Close::Wait,
        Background::Allowed | Background::Unsupported => Close::Hide,
        Background::Denied => refused(AskBody::NotAllowed),
        Background::Failed => refused(AskBody::Failed),
    }
}

/// The alert with `body` and without "Keep Testing in the Background".
const fn refused(body: AskBody) -> Close {
    Close::Ask {
        body,
        offer_background: false,
    }
}

/// What Quit does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quit {
    /// Cautes quits at once.
    Now,
    /// The window is shown and the alert "Quit and Stop the Test?" opens.
    AskStopAndQuit,
}

/// What Quit does while a run is `run`.
pub(crate) const fn quit(run: Run) -> Quit {
    match run {
        Run::Idle => Quit::Now,
        Run::Live => Quit::AskStopAndQuit,
    }
}

/// The subtitle of "Closing the Window During a Test" (ui.md 4174 to 4178).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Subtitle {
    /// Cautes stays reachable through its icon.
    Reachable,
    /// The desktop has no tray: Cautes asks.
    NoTray,
    /// Background running is not allowed: Cautes asks.
    NotAllowed,
}

/// The subtitle on `desktop`, its background the last reply: before any reply it reads as
/// allowed, and with neither a tray nor the right it names the tray (ui.md 4195).
pub(crate) const fn subtitle(desktop: Desktop) -> Subtitle {
    if !desktop.tray {
        return Subtitle::NoTray;
    }
    match desktop.background {
        Background::Denied => Subtitle::NotAllowed,
        Background::Unasked
        | Background::Pending
        | Background::Allowed
        | Background::Failed
        | Background::Unsupported => Subtitle::Reachable,
    }
}

/// A close attempt, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AttemptId(u64);

/// A response of the alert "A Test Is Running".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Response {
    /// "Keep Window Open", also the close response.
    KeepWindowOpen,
    /// "Keep Testing in the Background".
    KeepTesting,
    /// "Stop Test and Close".
    StopAndClose,
}

/// What the application does for the close attempts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Send the attempt's request to the Background portal, after the previous request ended.
    Request(AttemptId),
    /// Close the attempt's request if it is still open: its reply only updates the cached state.
    Withdraw(AttemptId),
    /// Wait up to two seconds for the attempt's reply before asking.
    Patience(AttemptId),
    /// [`Close::Hide`].
    Hide,
    /// [`Close::HideIdle`].
    HideIdle,
    /// [`Close::Quit`].
    Quit,
    /// [`Close::StopAndQuit`].
    StopAndQuit,
    /// Open the alert "A Test Is Running" of the attempt, or update the one open in place.
    ShowAlert {
        /// The attempt it answers for.
        attempt: AttemptId,
        /// Its body.
        body: AskBody,
        /// Whether it offers "Keep Testing in the Background".
        offer_background: bool,
    },
    /// Close the alert "A Test Is Running", if it is open.
    CloseAlert,
}

/// The moment of a close attempt, as the application sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Situation {
    /// "Closing the Window During a Test".
    pub(crate) preference: ClosePreference,
    /// Whether a tray shows Cautes's icon now.
    pub(crate) tray: bool,
    /// The live run, if any.
    pub(crate) run: Option<RunToken>,
}

impl Situation {
    const fn run(&self) -> Run {
        if self.run.is_some() {
            Run::Live
        } else {
            Run::Idle
        }
    }
}

/// The current close attempt.
#[derive(Clone, Copy, Debug)]
struct Attempt {
    id: AttemptId,
    /// The live run it is bound to, if any.
    run: Option<RunToken>,
    preference: ClosePreference,
    /// Its reply so far.
    reply: Background,
    /// Whether it sent its one request.
    requested: bool,
    /// The alert it shows, if any: its body and whether it offers the background.
    alert: Option<(AskBody, bool)>,
    /// "Keep Testing in the Background" was chosen and waits for the reply.
    consented: bool,
}

/// The close attempts of the application: at most one is current, and each sends at most one
/// request (architecture.md, "Desktop integration").
#[derive(Debug, Default)]
pub(crate) struct Attempts {
    last: u64,
    current: Option<Attempt>,
    /// The last reply of any attempt, for the subtitle of Preferences.
    cached: Background,
}

impl Attempts {
    /// The last reply of any attempt.
    pub(crate) const fn cached(&self) -> Background {
        self.cached
    }

    /// Whether a close attempt is current.
    #[cfg(test)]
    pub(crate) const fn is_current(&self) -> bool {
        self.current.is_some()
    }

    /// The window is closed in `situation`; `known` is what is known of the background right
    /// before asking: [`Background::Unsupported`] for an unsandboxed Cautes, [`Background::Unasked`]
    /// otherwise. A newer close cancels the attempt before it.
    pub(crate) fn close(&mut self, situation: Situation, known: Background) -> Vec<Effect> {
        let mut effects = self.cancel();
        self.last += 1;
        let id = AttemptId(self.last);
        self.current = Some(Attempt {
            id,
            run: situation.run,
            preference: situation.preference,
            reply: known,
            requested: false,
            alert: None,
            consented: false,
        });
        effects.extend(self.decide(situation));
        effects
    }

    /// The reply `background` to the request of `attempt`, in `situation`. It continues the attempt
    /// only if that is current and its run still the live run; otherwise it only updates the
    /// cached state. A reply never hides the window once the alert is open.
    pub(crate) fn reply(
        &mut self,
        attempt: AttemptId,
        background: Background,
        situation: Situation,
    ) -> Vec<Effect> {
        if background != Background::Pending {
            self.cached = background;
        }
        let Some(current) = self.current.as_mut() else {
            return Vec::new();
        };
        if current.id != attempt || current.run != situation.run {
            return Vec::new();
        }
        current.reply = background;
        if let Some((body, offer)) = current.alert {
            let desktop = Desktop {
                tray: situation.tray,
                background,
            };
            let (new_body, new_offer) = match keep_testing(desktop) {
                Close::Hide => (AskBody::Choose, true),
                Close::Ask {
                    body,
                    offer_background,
                } => (body, offer_background),
                Close::Request | Close::Wait => (body, offer),
                Close::HideIdle | Close::Quit | Close::StopAndQuit => (body, false),
            };
            if (new_body, new_offer) == (body, offer) {
                return Vec::new();
            }
            current.alert = Some((new_body, new_offer));
            return vec![Effect::ShowAlert {
                attempt,
                body: new_body,
                offer_background: new_offer,
            }];
        }
        self.decide(situation)
    }

    /// Two seconds passed since `attempt` sent its request: with no reply yet and a live run, the
    /// alert opens with the "still asking" body.
    pub(crate) fn patience_over(
        &mut self,
        attempt: AttemptId,
        situation: Situation,
    ) -> Vec<Effect> {
        let Some(current) = self.current.as_mut() else {
            return Vec::new();
        };
        if current.id != attempt
            || current.run != situation.run
            || current.reply != Background::Pending
            || current.alert.is_some()
            || current.consented
            || situation.run.is_none()
        {
            return Vec::new();
        }
        current.alert = Some((AskBody::Pending, false));
        vec![Effect::ShowAlert {
            attempt,
            body: AskBody::Pending,
            offer_background: false,
        }]
    }

    /// The user chose `response` in the alert of `attempt`, in `situation`.
    pub(crate) fn respond(
        &mut self,
        attempt: AttemptId,
        response: Response,
        situation: Situation,
    ) -> Vec<Effect> {
        let Some(current) = self.current.as_mut() else {
            return Vec::new();
        };
        if current.id != attempt {
            return Vec::new();
        }
        match response {
            Response::KeepWindowOpen => self.cancel(),
            Response::StopAndClose => {
                let mut effects = self.cancel();
                if situation.run.is_some() {
                    effects.push(Effect::StopAndQuit);
                }
                effects
            }
            Response::KeepTesting => {
                if current.run != situation.run
                    || !current.alert.is_some_and(|(_, offered)| offered)
                {
                    return Vec::new();
                }
                // The user's consent: it is not fed back through a close, which would open the
                // same alert again.
                current.consented = true;
                current.alert = None;
                current.preference = ClosePreference::KeepTesting;
                self.decide(situation)
            }
        }
    }

    /// Cancels the current attempt: "Keep Window Open", the alert closed, a quit, the run ending,
    /// the window shown again. Its request is withdrawn if it is still open.
    pub(crate) fn cancel(&mut self) -> Vec<Effect> {
        let Some(current) = self.current.take() else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        if current.requested && current.reply == Background::Pending {
            effects.push(Effect::Withdraw(current.id));
        }
        if current.alert.is_some() {
            effects.push(Effect::CloseAlert);
        }
        effects
    }

    /// The run of the current attempt ended: the attempt is cancelled.
    pub(crate) fn run_ended(&mut self, token: RunToken) -> Vec<Effect> {
        if self
            .current
            .is_some_and(|current| current.run == Some(token))
        {
            return self.cancel();
        }
        Vec::new()
    }

    /// Applies the rules to the current attempt in `situation`.
    fn decide(&mut self, situation: Situation) -> Vec<Effect> {
        let Some(current) = self.current.as_mut() else {
            return Vec::new();
        };
        let desktop = Desktop {
            tray: situation.tray,
            background: current.reply,
        };
        let run = situation.run();
        let mut decided = close(current.preference, desktop, run);
        // Each attempt sends at most one request: a second would be another prompt.
        if decided == Close::Request && current.requested {
            decided = close(
                current.preference,
                Desktop {
                    background: Background::Failed,
                    ..desktop
                },
                run,
            );
        }
        let id = current.id;
        match decided {
            Close::Request => {
                current.requested = true;
                current.reply = Background::Pending;
                let mut effects = vec![Effect::Request(id)];
                if run == Run::Live && !current.consented {
                    effects.push(Effect::Patience(id));
                }
                effects
            }
            Close::Wait => Vec::new(),
            Close::Ask {
                body,
                offer_background,
            } => {
                current.alert = Some((body, offer_background));
                vec![Effect::ShowAlert {
                    attempt: id,
                    body,
                    offer_background,
                }]
            }
            Close::Hide => {
                self.current = None;
                vec![Effect::Hide]
            }
            Close::HideIdle => {
                self.current = None;
                vec![Effect::HideIdle]
            }
            Close::Quit => {
                self.current = None;
                vec![Effect::Quit]
            }
            Close::StopAndQuit => {
                self.current = None;
                vec![Effect::StopAndQuit]
            }
        }
    }
}

#[cfg(test)]
mod tests;
