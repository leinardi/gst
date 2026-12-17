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

//! The decisions of a close and the close attempts, against ui.md, "Closing the window and
//! quitting", and the rules of architecture.md, "Desktop integration".

use super::*;

const LIVE: RunToken = RunToken::for_tests(1);

fn situation(preference: ClosePreference, tray: bool, run: Option<RunToken>) -> Situation {
    Situation {
        preference,
        tray,
        run,
    }
}

fn ask(body: AskBody, offer_background: bool) -> Close {
    Close::Ask {
        body,
        offer_background,
    }
}

const PREFERENCES: [ClosePreference; 3] = [
    ClosePreference::KeepTesting,
    ClosePreference::Ask,
    ClosePreference::Stop,
];

const BACKGROUNDS: [Background; 6] = [
    Background::Unasked,
    Background::Pending,
    Background::Allowed,
    Background::Denied,
    Background::Failed,
    Background::Unsupported,
];

/// Every preference, tray, background and run against ui.md 437 to 455, in that order of rules.
#[test]
fn every_close_follows_the_rules_in_their_order() {
    for preference in PREFERENCES {
        for tray in [true, false] {
            for background in BACKGROUNDS {
                for run in [Run::Idle, Run::Live] {
                    let desktop = Desktop { tray, background };
                    let expected = match (run, preference) {
                        // No run is live: the window closes without a question.
                        (Run::Idle, _) if !tray => Close::Quit,
                        (Run::Idle, _) => match background {
                            Background::Unasked => Close::Request,
                            Background::Pending => Close::Wait,
                            Background::Allowed | Background::Unsupported => Close::HideIdle,
                            Background::Denied | Background::Failed => Close::Quit,
                        },
                        // 1. "Stop the test".
                        (Run::Live, ClosePreference::Stop) => Close::StopAndQuit,
                        // 2. No tray: the alert with two responses, naming the missing right
                        // when it is refused.
                        (Run::Live, _) if !tray => ask(
                            if background == Background::Denied {
                                AskBody::NotAllowed
                            } else {
                                AskBody::NoTray
                            },
                            false,
                        ),
                        // 3. "Ask": three responses, whatever the cached reply.
                        (Run::Live, ClosePreference::Ask) => ask(AskBody::Choose, true),
                        // 4. "Keep testing in the background": hidden only on a grant.
                        (Run::Live, ClosePreference::KeepTesting) => match background {
                            Background::Unasked => Close::Request,
                            Background::Pending => Close::Wait,
                            Background::Allowed | Background::Unsupported => Close::Hide,
                            Background::Denied => ask(AskBody::NotAllowed, false),
                            Background::Failed => ask(AskBody::Failed, false),
                        },
                    };
                    assert_eq!(
                        close(preference, desktop, run),
                        expected,
                        "{preference:?} {desktop:?} {run:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn quit_asks_only_during_a_run() {
    assert_eq!(quit(Run::Idle), Quit::Now);
    assert_eq!(quit(Run::Live), Quit::AskStopAndQuit);
}

#[test]
fn the_subtitle_names_the_tray_first_and_reads_allowed_before_any_reply() {
    for background in BACKGROUNDS {
        assert_eq!(
            subtitle(Desktop {
                tray: false,
                background
            }),
            Subtitle::NoTray
        );
        let expected = if background == Background::Denied {
            Subtitle::NotAllowed
        } else {
            Subtitle::Reachable
        };
        assert_eq!(
            subtitle(Desktop {
                tray: true,
                background
            }),
            expected,
            "{background:?}"
        );
    }
}

/// The requests an attempt sent, out of its effects.
fn requests(effects: &[Effect]) -> usize {
    effects
        .iter()
        .filter(|effect| matches!(effect, Effect::Request(_)))
        .count()
}

/// The attempt of the first request in `effects`.
fn requested(effects: &[Effect]) -> AttemptId {
    effects
        .iter()
        .find_map(|effect| {
            if let Effect::Request(id) = effect {
                Some(*id)
            } else {
                None
            }
        })
        .expect("a request")
}

/// The attempt of the alert in `effects`, with its body and offer.
fn alert(effects: &[Effect]) -> (AttemptId, AskBody, bool) {
    effects
        .iter()
        .find_map(|effect| {
            if let Effect::ShowAlert {
                attempt,
                body,
                offer_background,
            } = effect
            {
                Some((*attempt, *body, *offer_background))
            } else {
                None
            }
        })
        .expect("an alert")
}

#[test]
fn a_close_while_the_reply_is_pending_keeps_the_window_and_asks() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let effects = attempts.close(now, Background::Unasked);
    let id = requested(&effects);
    assert_eq!(effects, [Effect::Request(id), Effect::Patience(id)]);
    assert_eq!(
        attempts.patience_over(id, now),
        [Effect::ShowAlert {
            attempt: id,
            body: AskBody::Pending,
            offer_background: false
        }]
    );
}

#[test]
fn a_fresh_grant_within_two_seconds_hides_without_an_alert() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let id = requested(&attempts.close(now, Background::Unasked));
    assert_eq!(attempts.reply(id, Background::Allowed, now), [Effect::Hide]);
    assert!(attempts.patience_over(id, now).is_empty(), "no alert after");
    assert!(!attempts.is_current());
}

#[test]
fn a_cached_grant_then_revoked_hides_only_on_the_new_reply() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let first = requested(&attempts.close(now, Background::Unasked));
    assert_eq!(
        attempts.reply(first, Background::Allowed, now),
        [Effect::Hide]
    );
    // Revoked in Settings; the window was shown again and is closed once more.
    let effects = attempts.close(now, Background::Unasked);
    let second = requested(&effects);
    assert_ne!(first, second);
    assert!(
        !effects.contains(&Effect::Hide),
        "the cached grant hides nothing"
    );
    assert_eq!(
        attempts.reply(second, Background::Denied, now),
        [Effect::ShowAlert {
            attempt: second,
            body: AskBody::NotAllowed,
            offer_background: false
        }]
    );
    assert_eq!(attempts.cached(), Background::Denied);
}

#[test]
fn ask_opens_the_alert_first_and_one_attempt_sends_one_request() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::Ask, true, Some(LIVE));
    let effects = attempts.close(now, Background::Unasked);
    assert_eq!(requests(&effects), 0, "no request before the user chose");
    let (id, body, offer) = alert(&effects);
    assert_eq!((body, offer), (AskBody::Choose, true));
    let effects = attempts.respond(id, Response::KeepTesting, now);
    assert_eq!(effects, [Effect::Request(id)], "exactly one request");
    // The reply refuses: the alert opens again without the background, and nothing is asked.
    let effects = attempts.reply(id, Background::Denied, now);
    assert_eq!(
        effects,
        [Effect::ShowAlert {
            attempt: id,
            body: AskBody::NotAllowed,
            offer_background: false
        }]
    );
    assert!(
        attempts.respond(id, Response::KeepTesting, now).is_empty(),
        "not offered any more: no second request"
    );
}

#[test]
fn keep_testing_with_a_fresh_grant_hides_with_no_second_alert() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::Ask, true, Some(LIVE));
    let (id, _, _) = alert(&attempts.close(now, Background::Unasked));
    attempts.respond(id, Response::KeepTesting, now);
    assert_eq!(attempts.reply(id, Background::Allowed, now), [Effect::Hide]);
}

#[test]
fn a_late_grant_after_the_attempt_ended_only_updates_the_cached_state() {
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    // After "Keep Window Open".
    let mut attempts = Attempts::default();
    let id = requested(&attempts.close(now, Background::Unasked));
    let (alerted, _, _) = alert(&attempts.patience_over(id, now));
    assert_eq!(
        attempts.respond(alerted, Response::KeepWindowOpen, now),
        [Effect::Withdraw(id), Effect::CloseAlert]
    );
    assert_eq!(
        attempts.reply(id, Background::Allowed, now),
        [] as [crate::background::Effect; 0]
    );
    assert_eq!(attempts.cached(), Background::Allowed);
    // After the run ended.
    let mut attempts = Attempts::default();
    let id = requested(&attempts.close(now, Background::Unasked));
    assert_eq!(attempts.run_ended(LIVE), [Effect::Withdraw(id)]);
    let idle = situation(ClosePreference::KeepTesting, true, None);
    assert_eq!(
        attempts.reply(id, Background::Allowed, idle),
        [] as [crate::background::Effect; 0]
    );
    // After a quit.
    let mut attempts = Attempts::default();
    let id = requested(&attempts.close(now, Background::Unasked));
    assert_eq!(attempts.cancel(), [Effect::Withdraw(id)]);
    assert_eq!(
        attempts.reply(id, Background::Allowed, now),
        [] as [crate::background::Effect; 0]
    );
}

#[test]
fn stop_the_test_stops_with_no_request() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::Stop, true, Some(LIVE));
    assert_eq!(
        attempts.close(now, Background::Unasked),
        [Effect::StopAndQuit]
    );
}

#[test]
fn a_failure_while_sandboxed_asks() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let id = requested(&attempts.close(now, Background::Unasked));
    assert_eq!(
        attempts.reply(id, Background::Failed, now),
        [Effect::ShowAlert {
            attempt: id,
            body: AskBody::Failed,
            offer_background: false
        }]
    );
}

#[test]
fn unsupported_hides_without_a_request() {
    let mut attempts = Attempts::default();
    let live = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    assert_eq!(
        attempts.close(live, Background::Unsupported),
        [Effect::Hide]
    );
    let idle = situation(ClosePreference::KeepTesting, true, None);
    assert_eq!(
        attempts.close(idle, Background::Unsupported),
        [Effect::HideIdle]
    );
}

#[test]
fn denied_then_granted_in_settings_offers_the_background_again() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::Ask, true, Some(LIVE));
    let (id, _, _) = alert(&attempts.close(now, Background::Unasked));
    attempts.respond(id, Response::KeepTesting, now);
    attempts.reply(id, Background::Denied, now);
    attempts.respond(id, Response::KeepWindowOpen, now);
    // Granted in Settings; the same process, a second close.
    let (second, body, offer) = alert(&attempts.close(now, Background::Unasked));
    assert_eq!(
        (body, offer),
        (AskBody::Choose, true),
        "the denial removes nothing"
    );
    assert_eq!(
        attempts.respond(second, Response::KeepTesting, now),
        [Effect::Request(second)]
    );
    assert_eq!(
        attempts.reply(second, Background::Allowed, now),
        [Effect::Hide]
    );
}

#[test]
fn a_close_with_no_run_waits_for_the_reply() {
    let idle = situation(ClosePreference::KeepTesting, true, None);
    for (reply, expected) in [
        (Background::Allowed, Effect::HideIdle),
        (Background::Denied, Effect::Quit),
        (Background::Failed, Effect::Quit),
    ] {
        let mut attempts = Attempts::default();
        let effects = attempts.close(idle, Background::Unasked);
        let id = requested(&effects);
        assert_eq!(effects, [Effect::Request(id)], "no patience without a run");
        assert_eq!(
            attempts.patience_over(id, idle),
            [] as [crate::background::Effect; 0]
        );
        assert_eq!(attempts.reply(id, reply, idle), [expected], "{reply:?}");
    }
    // Without a tray Cautes quits and asks nothing.
    let mut attempts = Attempts::default();
    let bare = situation(ClosePreference::KeepTesting, false, None);
    assert_eq!(attempts.close(bare, Background::Unasked), [Effect::Quit]);
}

#[test]
fn a_tray_gone_while_asking_never_hides_the_window() {
    let with_tray = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let gone = situation(ClosePreference::KeepTesting, false, Some(LIVE));
    let no_tray_alert = |id| Effect::ShowAlert {
        attempt: id,
        body: AskBody::NoTray,
        offer_background: false,
    };
    // "Keep testing in the background": the late grant opens the no-tray alert.
    let mut attempts = Attempts::default();
    let id = requested(&attempts.close(with_tray, Background::Unasked));
    assert_eq!(
        attempts.reply(id, Background::Allowed, gone),
        [no_tray_alert(id)]
    );
    // "Ask": "Keep Testing in the Background" chosen after the tray went away.
    let mut attempts = Attempts::default();
    let asking = situation(ClosePreference::Ask, true, Some(LIVE));
    let (id, _, _) = alert(&attempts.close(asking, Background::Unasked));
    assert_eq!(
        attempts.respond(id, Response::KeepTesting, gone),
        [no_tray_alert(id)]
    );
    // The same with the request sent, the tray going while it is in flight.
    let mut attempts = Attempts::default();
    let (id, _, _) = alert(&attempts.close(asking, Background::Unasked));
    attempts.respond(id, Response::KeepTesting, asking);
    assert_eq!(
        attempts.reply(id, Background::Allowed, gone),
        [no_tray_alert(id)]
    );
    // No run: the late grant quits.
    let mut attempts = Attempts::default();
    let idle = situation(ClosePreference::KeepTesting, true, None);
    let id = requested(&attempts.close(idle, Background::Unasked));
    let idle_gone = situation(ClosePreference::KeepTesting, false, None);
    assert_eq!(
        attempts.reply(id, Background::Allowed, idle_gone),
        [Effect::Quit]
    );
}

#[test]
fn a_reply_while_the_alert_is_open_updates_it_in_place() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::KeepTesting, true, Some(LIVE));
    let id = requested(&attempts.close(now, Background::Unasked));
    attempts.patience_over(id, now);
    assert_eq!(
        attempts.reply(id, Background::Allowed, now),
        [Effect::ShowAlert {
            attempt: id,
            body: AskBody::Choose,
            offer_background: true
        }],
        "the grant adds the background, and hides nothing by itself"
    );
    assert_eq!(
        attempts.respond(id, Response::KeepTesting, now),
        [Effect::Hide],
        "this attempt's grant, with no new request"
    );
}

#[test]
fn stop_test_and_close_stops_and_quits() {
    let mut attempts = Attempts::default();
    let now = situation(ClosePreference::Ask, true, Some(LIVE));
    let (id, _, _) = alert(&attempts.close(now, Background::Unasked));
    assert_eq!(
        attempts.respond(id, Response::StopAndClose, now),
        [Effect::CloseAlert, Effect::StopAndQuit]
    );
}

#[test]
fn a_newer_close_cancels_the_attempt_before_it() {
    let mut attempts = Attempts::default();
    let idle = situation(ClosePreference::KeepTesting, true, None);
    let first = requested(&attempts.close(idle, Background::Unasked));
    let effects = attempts.close(idle, Background::Unasked);
    assert_eq!(effects.first(), Some(&Effect::Withdraw(first)));
    let second = requested(&effects);
    assert_eq!(
        attempts.reply(first, Background::Allowed, idle),
        [] as [crate::background::Effect; 0]
    );
    assert_eq!(
        attempts.reply(second, Background::Allowed, idle),
        [Effect::HideIdle]
    );
}
