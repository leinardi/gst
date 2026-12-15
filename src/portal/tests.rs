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

//! The requests against the fake portal.

use std::time::Duration;

use gtk::glib;

use super::{
    fake::{BOTH, DEADLINE, Serve, until, with_fake},
    *,
};

#[test]
fn at_the_deadline_the_prompt_is_closed_and_the_next_request_waits_for_it() {
    with_fake(BOTH, |portal, fake| async move {
        let first = portal.request_background("test", DEADLINE, None);
        let second = portal.request_background("test", DEADLINE, Some(&first));
        assert_eq!(first.answer().await, Answer::Failed);
        first.finished().await;
        assert!(fake.closed(&first.path()), "the prompt is withdrawn");
        assert_eq!(second.answer().await, Answer::Failed);
        second.finished().await;
        assert!(fake.closed(&second.path()));
        let state = fake.state();
        assert_eq!(state.calls, 2);
        assert_eq!(state.most_live, 1, "never two requests open");
        assert!(state.live.is_empty());
    });
}

#[test]
fn a_method_reply_past_the_deadline_is_closed_once_it_comes() {
    with_fake(BOTH, |portal, fake| async move {
        let gate = fake.hold_replies();
        let first = portal.request_background("test", DEADLINE, None);
        let second = portal.request_background("test", DEADLINE, Some(&first));
        assert_eq!(first.answer().await, Answer::Failed, "the deadline answers");
        assert!(!first.is_finished(), "the reply is still awaited");
        assert!(
            fake.state().closes.is_empty(),
            "the early Close found no object"
        );
        assert_eq!(fake.state().calls, 1, "the next waits");
        gate.send(()).await.expect("the gate opens");
        first.finished().await;
        assert!(fake.closed(&first.path()));
        until("the second request", || fake.state().calls == 2).await;
        gate.send(()).await.expect("the gate opens");
        second.finished().await;
        let state = fake.state();
        assert_eq!(state.most_live, 1);
        assert!(state.live.is_empty());
    });
}

#[test]
fn a_returned_path_that_differs_is_the_one_closed() {
    with_fake(BOTH, |portal, fake| async move {
        fake.state().other_path = true;
        let request = portal.request_background("test", DEADLINE, None);
        request.finished().await;
        let path = request.path();
        assert!(path.ends_with("_other"), "{path}");
        assert!(fake.closed(&path));
        assert!(fake.state().live.is_empty());
    });
}

#[test]
fn a_cancellation_before_the_reply_stays_pending_until_a_close_succeeds() {
    for call in [Call::Background, Call::Inhibit] {
        with_fake(BOTH, |portal, fake| async move {
            let gate = fake.hold_replies();
            let request = match call {
                Call::Background => portal.request_background("test", BACKGROUND_DEADLINE, None),
                Call::Inhibit => portal.inhibit("test"),
            };
            until("the call", || fake.state().calls == 1).await;
            // The run ended before the portal replied.
            request.cancel();
            glib::timeout_future(Duration::from_millis(50)).await;
            assert!(!request.is_finished(), "{call:?}: pending");
            gate.send(()).await.expect("the gate opens");
            request.finished().await;
            assert!(fake.closed(&request.path()), "{call:?}");
            assert!(fake.state().live.is_empty(), "{call:?}: no request left");
        });
    }
}

#[test]
fn a_late_inhibitor_is_closed_after_its_success() {
    with_fake(BOTH, |portal, fake| async move {
        fake.state().close_after_response = true;
        let gate = fake.hold_replies();
        let request = portal.inhibit("test");
        until("the call", || fake.state().calls == 1).await;
        request.cancel();
        gate.send(()).await.expect("the gate opens");
        // Exported, not answered: Close is refused, the cancellation stays.
        until("a refused Close", || {
            fake.state().closes.iter().any(|(_, accepted)| !accepted)
        })
        .await;
        assert!(!request.is_finished());
        let path = request.path();
        fake.respond(&path, 0).await;
        request.finished().await;
        assert!(fake.closed(&path), "the retry closes it");
        assert!(fake.state().live.is_empty(), "no inhibitor left");
    });
}

#[test]
fn an_inhibitor_is_held_until_cancelled() {
    with_fake(BOTH, |portal, fake| async move {
        let request = portal.inhibit("test");
        until("the call", || fake.state().calls == 1).await;
        let path = request.path();
        until("the export", || fake.state().live.contains(&path)).await;
        fake.respond(&path, 0).await;
        assert_eq!(request.answer().await, Answer::Granted);
        glib::timeout_future(Duration::from_millis(50)).await;
        assert!(!request.is_finished(), "held");
        request.cancel();
        request.finished().await;
        assert!(fake.closed(&path));
    });
}

#[test]
fn answers_of_the_background_request() {
    for (code, expected) in [
        (0, Answer::Granted),
        (1, Answer::Refused),
        (2, Answer::Failed),
    ] {
        with_fake(BOTH, |portal, fake| async move {
            fake.state().respond = Some(code);
            let request = portal.request_background("test", BACKGROUND_DEADLINE, None);
            assert_eq!(request.answer().await, expected, "{code}");
            request.finished().await;
            assert!(fake.state().closes.is_empty(), "nothing to close");
        });
    }
}

#[test]
fn a_portal_without_the_background_interface_is_unsupported() {
    with_fake(
        Serve {
            background: false,
            inhibit: true,
        },
        |portal, fake| async move {
            // Kept, so the fake's connection lives as long as the test.
            let _fake = fake;
            let request = portal.request_background("test", BACKGROUND_DEADLINE, None);
            assert_eq!(request.answer().await, Answer::Unsupported);
            request.finished().await;
        },
    );
}

#[test]
fn request_paths_carry_the_sender_without_its_colon() {
    assert_eq!(sender_part(":1.234"), "1_234");
}

#[test]
fn a_request_withdrawn_while_it_waits_is_never_sent() {
    with_fake(BOTH, |portal, fake| async move {
        let gate = fake.hold_replies();
        let first = portal.request_background("test", DEADLINE, None);
        let second = portal.request_background("test", DEADLINE, Some(&first));
        until("the first call", || fake.state().calls == 1).await;
        second.cancel();
        gate.send(()).await.expect("the gate opens");
        first.finished().await;
        second.finished().await;
        assert_eq!(second.answer().await, Answer::Withdrawn);
        assert_eq!(fake.state().calls, 1, "no prompt for a withdrawn close");
    });
}
