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

//! Ctrl+C read as a key, for a run started from a terminal (docs/architecture.md, "The command
//! line"). Under `flatpak run` the terminal's foreground process group holds the sandbox's
//! wrapper too, and the wrapper has no handler for SIGINT: a Ctrl+C that the terminal turned into
//! a signal would end the wrapper at once, the shell would take the terminal back while the run
//! was still stopping, and the exit status would be lost. So while a run goes on, the terminal
//! sends no signals for its keys; [`TerminalKeys`] reads them, and the interrupt key (Ctrl+C)
//! stops the run as SIGINT would. The terminal's settings come back when it is dropped.

use std::{
    io,
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec},
    termios::{self, LocalModes, OptionalActions, SpecialCodeIndex, Termios},
};

/// How often the reader looks whether it has to end.
const TURN: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 100_000_000,
};

/// The keys of a terminal, read while a run goes on: the terminal turns no key into a signal and
/// echoes nothing, and its interrupt key sets the flag it was started with. Dropping it ends the
/// reader and gives the terminal back its settings.
#[derive(Debug)]
pub struct TerminalKeys {
    terminal: OwnedFd,
    saved: Termios,
    done: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl TerminalKeys {
    /// Reads the keys of `terminal` (a duplicate of it is kept), setting `interrupted` on the
    /// interrupt key; none when `terminal` is not a terminal, or is one whose foreground is another
    /// process group (a run started in the background leaves the terminal alone). In a sandbox
    /// whose process groups are outside its PID namespace the foreground cannot be told; a run
    /// started there in the background stops on SIGTTOU here, as any program that sets the terminal
    /// does, and goes on once brought to the foreground.
    ///
    /// # Errors
    ///
    /// The terminal's settings cannot be read or changed, or the reader cannot be started.
    pub fn start(terminal: impl AsFd, interrupted: Arc<AtomicBool>) -> io::Result<Option<Self>> {
        let terminal = terminal.as_fd();
        if !termios::isatty(terminal) {
            return Ok(None);
        }
        if termios::tcgetpgrp(terminal)
            .is_ok_and(|foreground| foreground != rustix::process::getpgrp())
        {
            return Ok(None);
        }
        let terminal = terminal.try_clone_to_owned()?;
        let saved = termios::tcgetattr(&terminal)?;
        let interrupt = saved.special_codes[SpecialCodeIndex::VINTR];
        let mut keys = saved.clone();
        keys.local_modes
            .remove(LocalModes::ISIG | LocalModes::ICANON | LocalModes::ECHO);
        keys.special_codes[SpecialCodeIndex::VMIN] = 1;
        keys.special_codes[SpecialCodeIndex::VTIME] = 0;
        termios::tcsetattr(&terminal, OptionalActions::Now, &keys)?;
        let done = Arc::new(AtomicBool::new(false));
        let reading = terminal.try_clone();
        let reader = reading.and_then(|reading| {
            let done = Arc::clone(&done);
            thread::Builder::new()
                .name("cautes-keys".to_owned())
                .spawn(move || read_keys(&reading, interrupt, &interrupted, &done))
        });
        match reader {
            Ok(reader) => Ok(Some(Self {
                terminal,
                saved,
                done,
                reader: Some(reader),
            })),
            Err(error) => {
                let _restored = termios::tcsetattr(&terminal, OptionalActions::Now, &saved);
                Err(error)
            }
        }
    }
}

impl Drop for TerminalKeys {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ended = reader.join();
        }
        if let Err(error) = termios::tcsetattr(&self.terminal, OptionalActions::Now, &self.saved) {
            tracing::warn!(%error, "the terminal's settings could not be restored");
        }
    }
}

/// The reader: sets `interrupted` when `interrupt` comes, until `done` or the end of input.
fn read_keys(terminal: &OwnedFd, interrupt: u8, interrupted: &AtomicBool, done: &AtomicBool) {
    let mut buffer = [0_u8; 64];
    while !done.load(Ordering::Acquire) {
        let mut polled = [PollFd::new(terminal, PollFlags::IN)];
        match rustix::event::poll(&mut polled, Some(&TURN)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(_) => return,
        }
        match rustix::io::read(terminal, &mut buffer) {
            Ok(0) => return,
            Ok(count) => {
                if buffer[..count].contains(&interrupt) {
                    interrupted.store(true, Ordering::Release);
                }
            }
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rustix::{
        fs::{Mode, OFlags},
        pty::{self, OpenptFlags},
    };

    use super::*;

    /// A pseudo-terminal: its controller and the terminal end.
    fn pseudo_terminal() -> (OwnedFd, OwnedFd) {
        let controller =
            pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("a pseudo-terminal");
        pty::grantpt(&controller).expect("granted");
        pty::unlockpt(&controller).expect("unlocked");
        let name = pty::ptsname(&controller, Vec::new()).expect("its name");
        let terminal = rustix::fs::open(
            name.as_c_str(),
            OFlags::RDWR | OFlags::NOCTTY,
            Mode::empty(),
        )
        .expect("its terminal end");
        (controller, terminal)
    }

    /// Whether `flag` is set within about 5 s.
    fn wait_for(flag: &AtomicBool) -> bool {
        (0..500).any(|_| {
            let set = flag.load(Ordering::Acquire);
            if !set {
                thread::sleep(Duration::from_millis(10));
            }
            set
        })
    }

    #[test]
    fn ctrl_c_is_a_key_while_it_reads_and_the_terminal_comes_back_after() {
        let (controller, terminal) = pseudo_terminal();
        let before = termios::tcgetattr(&terminal).expect("settings");
        assert!(before.local_modes.contains(LocalModes::ISIG));
        let interrupted = Arc::new(AtomicBool::new(false));
        let keys = TerminalKeys::start(&terminal, Arc::clone(&interrupted))
            .expect("started")
            .expect("a terminal");
        let during = termios::tcgetattr(&terminal).expect("settings");
        assert!(
            !during
                .local_modes
                .intersects(LocalModes::ISIG | LocalModes::ICANON | LocalModes::ECHO)
        );

        rustix::io::write(&controller, b"x").expect("a key");
        thread::sleep(Duration::from_millis(200));
        assert!(
            !interrupted.load(Ordering::Acquire),
            "another key stops nothing"
        );
        rustix::io::write(
            &controller,
            &[before.special_codes[SpecialCodeIndex::VINTR]],
        )
        .expect("Ctrl+C");
        assert!(wait_for(&interrupted), "Ctrl+C sets the flag");

        drop(keys);
        let after = termios::tcgetattr(&terminal).expect("settings");
        assert_eq!(after.local_modes, before.local_modes);
        for index in [
            SpecialCodeIndex::VMIN,
            SpecialCodeIndex::VTIME,
            SpecialCodeIndex::VINTR,
        ] {
            assert_eq!(after.special_codes[index], before.special_codes[index]);
        }
    }

    #[test]
    fn what_is_not_a_terminal_is_left_alone() {
        let (reading, _writing) = rustix::pipe::pipe().expect("a pipe");
        assert!(
            TerminalKeys::start(&reading, Arc::new(AtomicBool::new(false)))
                .expect("no error")
                .is_none()
        );
    }
}
