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

//! Engines under their guard (docs/architecture.md, "Starting and ending processes"), with
//! `/bin/sh` scripts as engines: outcomes, ends, what is left behind, the engines lock and the
//! Mlucas report FIFO. Each script names its processes by a sleep length of its own and writes
//! their pids to a file, so the test can check that every one is gone.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use engine::driver::mlucas;
use engine::inventory::{CpuMask, Engine, Inventory};
use engine::process::{
    Cause, Control, Ending, Exit, Failure, Flow, Hook, Launch, Report, Start, Status,
};
use engine::schedule::{self, Phase, Schedule};
use machine::features::MlucasBuild;
use machine::time::{Clock, SystemClock};
use rustix::fs::{FlockOperation, Mode, OFlags};
use rustix::process::{Pid, Signal};

const GUARD: &str = env!("CARGO_BIN_EXE_cautes-engine-guard");

/// How long a guard may take to start, and to end once asked.
const BOUND: Duration = Duration::from_secs(20);

/// The environment variable that tells the owner helper where to work.
const OWNER_DIR: &str = "CAUTES_TEST_OWNER_DIR";

/// A temporary directory with an engines lock file, and a working directory per engine.
struct Bench {
    directory: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let bench = Self {
            directory: tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}")),
        };
        File::create(bench.lock()).unwrap_or_else(|error| panic!("lock file: {error}"));
        bench
    }

    fn at(directory: &Path) -> PathBuf {
        directory.join("engines.lock")
    }

    fn lock(&self) -> PathBuf {
        Self::at(self.directory.path())
    }

    fn workdir(&self, name: &str) -> PathBuf {
        let directory = self.directory.path().join(name);
        fs::create_dir(&directory).unwrap_or_else(|error| panic!("{name}: {error}"));
        directory
    }

    /// An engine running `script` in a working directory of its own.
    fn launch(&self, name: &str, script: &str) -> Launch {
        launch(&self.lock(), &self.workdir(name), script)
    }

    fn lock_free(&self) -> bool {
        lock_free(&self.lock())
    }
}

fn launch(lock: &Path, workdir: &Path, script: &str) -> Launch {
    Launch::new(GUARD, lock, workdir, "/bin/sh").args(["-c", script])
}

/// Whether the engines lock can be taken exclusively (and releases it at once).
fn lock_free(lock: &Path) -> bool {
    let file = File::open(lock).unwrap_or_else(|error| panic!("{}: {error}", lock.display()));
    rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive).is_ok()
}

/// The fields of `/proc/<pid>/stat` after the command name: state, ppid, pgrp, ...
fn stat(pid: i32) -> Option<Vec<String>> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, fields) = text.rsplit_once(')')?;
    Some(fields.split_ascii_whitespace().map(str::to_owned).collect())
}

/// Whether the process runs (exists and is not a zombie).
fn alive(pid: i32) -> bool {
    stat(pid).is_some_and(|fields| fields[0] != "Z")
}

/// The live processes whose process group is `group`.
fn members(group: i32) -> Vec<i32> {
    fs::read_dir("/proc")
        .unwrap_or_else(|error| panic!("/proc: {error}"))
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| {
            stat(*pid).is_some_and(|fields| fields[2] == group.to_string() && fields[0] != "Z")
        })
        .collect()
}

/// The pids a script wrote to `file`, one per line, waiting until there are `count`.
fn pids(file: &Path, count: usize) -> Vec<i32> {
    let clock = SystemClock::new();
    loop {
        let pids: Vec<i32> = fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.trim().parse().ok())
            .collect();
        if pids.len() >= count {
            return pids;
        }
        assert!(
            clock.now() < BOUND,
            "{} holds {pids:?}, not {count} pids",
            file.display()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// Asserts that every one of `pids` is gone within the bound.
fn assert_gone(pids: &[i32]) {
    let clock = SystemClock::new();
    while pids.iter().any(|pid| alive(*pid)) {
        assert!(
            clock.now() < BOUND,
            "still running: {:?}",
            pids.iter().filter(|pid| alive(**pid)).collect::<Vec<_>>()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn group_of(guarded: &engine::process::Guarded) -> i32 {
    i32::try_from(guarded.pid()).unwrap_or_else(|error| panic!("pid: {error}"))
}

/// A script that starts a silent grandchild in its group, and one that calls `setsid`, writes
/// their pids and its own to `pids`, and becomes a silent sleep.
fn family(tag: u32) -> String {
    format!(
        "sleep {a} & echo $! >> pids; setsid sleep {b} & echo $! >> pids; echo $$ >> pids; \
         exec sleep {c}",
        a = 100_000 + tag * 10,
        b = 100_001 + tag * 10,
        c = 100_002 + tag * 10
    )
}

fn ready(launch: &Launch) -> engine::process::Guarded {
    let mut guarded = launch
        .spawn()
        .unwrap_or_else(|error| panic!("spawn: {error}"));
    let start = guarded
        .wait_ready(&SystemClock::new(), BOUND)
        .unwrap_or_else(|error| panic!("ready: {error}"));
    assert!(matches!(start, Start::Ready(_)), "{start:?}");
    guarded
}

fn outcome(ending: Ending) -> engine::process::Outcome {
    let Ending::Outcome(outcome) = ending else {
        panic!("no outcome: {ending:?}");
    };
    outcome
}

#[test]
fn the_outcome_tells_an_exit_a_crash_and_a_term() {
    let bench = Bench::new();
    let clock = SystemClock::new();

    let mut exit = ready(&bench.launch("exit", "exit 1"));
    let ended = outcome(exit.wait_end(&clock, BOUND).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Code(1), Cause::Engine));

    let mut crash = ready(&bench.launch("crash", "kill -SEGV $$"));
    let ended = outcome(crash.wait_end(&clock, BOUND).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(11), Cause::Engine));

    // Ends on SIGTERM well within the grace: no SIGKILL was needed.
    let mut term = ready(&bench.launch("term", "exec sleep 100001"));
    term.send(Control::Term(BOUND)).unwrap();
    let ended = outcome(term.wait_end(&clock, BOUND * 2).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(15), Cause::Term));
    assert!(ended.ran < BOUND, "{ended:?}");
    assert!(bench.lock_free());
}

/// A launcher may block SIGTERM and SIGHUP, or ignore them: the engine must still start with both
/// delivered and at their default.
#[test]
fn an_engine_gets_sigterm_even_from_a_launcher_that_blocked_and_ignored_it() {
    let bench = Bench::new();
    let launcher = [
        "python3",
        "-c",
        "import os, signal, sys\n\
         signal.pthread_sigmask(signal.SIG_BLOCK, [signal.SIGTERM, signal.SIGHUP])\n\
         signal.signal(signal.SIGTERM, signal.SIG_IGN)\n\
         signal.signal(signal.SIGHUP, signal.SIG_IGN)\n\
         os.execv(sys.argv[1], sys.argv[1:])",
    ];
    let mut guarded = ready(
        &bench
            .launch("blocked", "exec sleep 100011")
            .launcher(launcher),
    );
    guarded.send(Control::Term(BOUND)).unwrap();
    let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND * 2).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(15), Cause::Term));
    assert!(ended.ran < BOUND, "{ended:?}");
}

#[test]
fn term_kill_and_a_stop_while_starting_leave_nothing() {
    let bench = Bench::new();
    let clock = SystemClock::new();
    for (name, control, cause, signal, tag) in [
        (
            "term",
            Control::Term(Duration::from_secs(1)),
            Cause::Term,
            15,
            2,
        ),
        ("kill", Control::Kill, Cause::Kill, 9, 3),
    ] {
        let mut guarded = ready(&bench.launch(name, &family(tag)));
        let family = pids(&bench.directory.path().join(name).join("pids"), 3);
        let group = group_of(&guarded);
        guarded.send(control).unwrap();
        let ended = outcome(guarded.wait_end(&clock, BOUND).unwrap());
        assert_eq!(
            (ended.exit, ended.cause),
            (Exit::Signal(signal), cause),
            "{name}"
        );
        assert_eq!(members(group), Vec::<i32>::new(), "{name}");
        assert_gone(&family);
    }

    // A stop before the engine exists: the guard is held before its lease.
    let resume = bench.directory.path().join("resume");
    let mut starting = bench
        .launch("starting", &family(4))
        .hook(Hook::PauseBeforeLease(resume.clone()))
        .spawn()
        .unwrap();
    let group = group_of(&starting);
    starting.send(Control::Kill).unwrap();
    File::create(&resume).unwrap();
    let ending = starting.wait_end(&clock, BOUND).unwrap();
    assert_eq!(ending, Ending::NotStarted(Failure::Stopped));
    assert_eq!(members(group), Vec::<i32>::new());
    // The engine never ran: it would have written its family first.
    assert!(!bench.directory.path().join("starting/pids").exists());
    assert!(bench.lock_free());
}

/// Not a test of its own: the owner the next tests kill, run as a child of the test process.
#[test]
#[ignore = "run by the tests that kill their owner"]
fn owner_helper() {
    let Some(directory) = std::env::var_os(OWNER_DIR).map(PathBuf::from) else {
        return;
    };
    let lock = Bench::at(&directory);
    let workdir = directory.join("engine");
    fs::create_dir(&workdir).unwrap();
    let pause = directory.join("resume");
    let launch = if directory.join("idle").exists() {
        // Inside a long idle window: the guard waits to start its engine.
        launch(&lock, &workdir, "touch started; exec sleep 100022")
            .load_idle(long_idle(), schedule::now().saturating_sub(ms(150)))
    } else if directory.join("pause").exists() {
        launch(&lock, &workdir, "touch started; exec sleep 100021")
            .hook(Hook::PauseBeforeLease(pause))
    } else {
        launch(&lock, &workdir, &family(5))
    };
    let mut guarded = launch.spawn().unwrap();
    fs::write(directory.join("guard.tmp"), guarded.pid().to_string()).unwrap();
    fs::rename(directory.join("guard.tmp"), directory.join("guard")).unwrap();
    if !directory.join("pause").exists() && !directory.join("idle").exists() {
        assert!(matches!(
            guarded.wait_ready(&SystemClock::new(), BOUND).unwrap(),
            Start::Ready(_)
        ));
        File::create(directory.join("ready")).unwrap();
    }
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

/// Starts the owner helper in `directory` and waits for `file` to appear there.
fn owner(directory: &Path, file: &str) -> std::process::Child {
    let test = std::env::current_exe().unwrap_or_else(|error| panic!("current exe: {error}"));
    let child = Command::new(test)
        .args(["owner_helper", "--exact", "--ignored", "--test-threads=1"])
        .env(OWNER_DIR, directory)
        .stdout(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("owner helper: {error}"));
    let clock = SystemClock::new();
    while !directory.join(file).exists() {
        assert!(clock.now() < BOUND, "the owner helper did not write {file}");
        thread::sleep(Duration::from_millis(10));
    }
    child
}

#[test]
fn an_owner_killed_with_sigkill_leaves_nothing_behind() {
    let bench = Bench::new();
    let directory = bench.directory.path();
    let mut helper = owner(directory, "ready");
    let family = pids(&directory.join("engine/pids"), 3);
    helper.kill().unwrap();
    helper.wait().unwrap();
    assert_gone(&family);
    let clock = SystemClock::new();
    while !bench.lock_free() {
        assert!(clock.now() < BOUND, "the engines lock is still held");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_engine_ends_with_the_thread_that_started_its_guard() {
    let bench = Bench::new();
    let launch = bench.launch("thread", &family(6));
    let list = bench.directory.path().join("thread/pids");
    // The kernel's parent-death signal follows the thread that forked the guard. The thread waits
    // for the whole family to exist before it ends.
    let (mut guarded, family) = thread::spawn(move || {
        let guarded = ready(&launch);
        (guarded, pids(&list, 3))
    })
    .join()
    .unwrap();
    let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND).unwrap());
    assert_eq!(ended.cause, Cause::Owner);
    assert_gone(&family);
    assert!(bench.lock_free());
}

#[test]
fn a_guard_that_dies_before_ready_takes_only_its_own_engine() {
    let bench = Bench::new();
    let clock = SystemClock::new();
    let mut healthy = ready(&bench.launch("healthy", &family(7)));
    let healthy_family = pids(&bench.directory.path().join("healthy/pids"), 3);

    let mut dying = bench
        .launch("dying", &family(8))
        .hook(Hook::DieAfterSpawn)
        .spawn()
        .unwrap();
    let group = group_of(&dying);
    let start = dying.wait_ready(&clock, BOUND).unwrap();
    assert_eq!(start, Start::Ended(Ending::GuardFailed));
    assert_eq!(members(group), Vec::<i32>::new());
    let family = fs::read_to_string(bench.directory.path().join("dying/pids")).unwrap_or_default();
    let family: Vec<i32> = family
        .lines()
        .filter_map(|line| line.parse().ok())
        .collect();
    assert_gone(&family);

    assert!(
        healthy_family.iter().all(|pid| alive(*pid)),
        "the healthy engine was touched"
    );
    assert!(!bench.lock_free());
    healthy.send(Control::Term(Duration::from_secs(1))).unwrap();
    let ended = outcome(healthy.wait_end(&clock, BOUND).unwrap());
    assert_eq!(ended.cause, Cause::Term);
    assert_gone(&healthy_family);
    assert!(bench.lock_free());
}

#[test]
fn a_guard_whose_owner_is_gone_starts_nothing() {
    let bench = Bench::new();
    let directory = bench.directory.path();
    File::create(directory.join("pause")).unwrap();
    let mut helper = owner(directory, "guard");
    let guard: i32 = fs::read_to_string(directory.join("guard"))
        .unwrap()
        .parse()
        .unwrap();
    helper.kill().unwrap();
    helper.wait().unwrap();
    // The replacement run: the paused guard holds no lease, so the lock can be taken.
    assert!(bench.lock_free());
    // The dead owner's status channel, read here: the guard says why it starts nothing.
    let status = rustix::fs::open(
        directory.join("engine/guard-status"),
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    let mut status = File::from(status);
    File::create(directory.join("resume")).unwrap();
    let clock = SystemClock::new();
    let mut said = Vec::new();
    loop {
        let mut chunk = [0_u8; 256];
        match status.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => said.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(clock.now() < BOUND, "the guard did not end");
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("guard-status: {error}"),
        }
    }
    assert_eq!(String::from_utf8_lossy(&said), "failed owner\n");
    assert_gone(&[guard]);
    assert!(!directory.join("engine/started").exists());
    assert!(bench.lock_free());
}

#[test]
fn a_missing_guard_starts_nothing() {
    let bench = Bench::new();
    let error = Launch::new(
        "/nonexistent/cautes-engine-guard",
        bench.lock(),
        bench.workdir("missing"),
        "/bin/true",
    )
    .spawn()
    .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn a_guard_killed_after_ready_leaves_no_engine_and_holds_the_lock_until_then() {
    let bench = Bench::new();
    let mut guarded = ready(&bench.launch("killed", &family(9)));
    let family = pids(&bench.directory.path().join("killed/pids"), 3);
    let group = group_of(&guarded);
    rustix::process::kill_process(Pid::from_raw(group).unwrap(), Signal::KILL).unwrap();
    // The engine still holds its inherited lease.
    assert!(!bench.lock_free());
    let ending = guarded.wait_end(&SystemClock::new(), BOUND).unwrap();
    assert_eq!(ending, Ending::GuardFailed);
    assert_eq!(members(group), Vec::<i32>::new());
    assert_gone(&family);
    assert!(bench.lock_free());
}

/// Reads a report FIFO until end of file, once the engine has ended.
fn drain(report: &mut Report) -> String {
    report.engine_ended();
    let clock = SystemClock::new();
    let mut buffer = Vec::new();
    while report
        .read(&mut buffer, 1 << 20)
        .unwrap_or_else(|error| panic!("report: {error}"))
        == Flow::Open
    {
        assert!(clock.now() < BOUND, "the report never ended");
        thread::sleep(Duration::from_millis(10));
    }
    String::from_utf8(buffer).unwrap_or_else(|error| panic!("report: {error}"))
}

/// An engine writing to the report FIFO given as its first argument.
fn reporting(bench: &Bench, name: &str, script: &str) -> (engine::process::Guarded, Report) {
    let workdir = bench.workdir(name);
    let report =
        Report::create(workdir.join("report")).unwrap_or_else(|error| panic!("report: {error}"));
    let launch = Launch::new(GUARD, bench.lock(), &workdir, "/bin/sh")
        .args(["-c", script, "sh"])
        .args([report.path()]);
    (ready(&launch), report)
}

#[test]
fn the_report_fifo_is_read_completely() {
    let bench = Bench::new();
    let clock = SystemClock::new();

    let (mut late, mut report) = reporting(
        &bench,
        "late",
        "sleep 2; echo one > \"$1\"; echo two > \"$1\"",
    );
    let ended = outcome(late.wait_end(&clock, BOUND).unwrap());
    assert_eq!(ended.exit, Exit::Code(0));
    assert_eq!(drain(&mut report), "one\ntwo\n");

    let (mut silent, mut report) = reporting(&bench, "silent", "exit 3");
    let ended = outcome(silent.wait_end(&clock, BOUND).unwrap());
    assert_eq!(ended.exit, Exit::Code(3));
    assert_eq!(drain(&mut report), "");

    let (mut last, mut report) = reporting(&bench, "last", "printf 'last\\n' > \"$1\"; exit 0");
    let ended = outcome(last.wait_end(&clock, BOUND).unwrap());
    assert_eq!(ended.exit, Exit::Code(0));
    assert_eq!(drain(&mut report), "last\n");
}

/// The bundled Mlucas writes its report lines to the FIFO. Needs the engines: in the Devel Flatpak's
/// tests, strict (`CAUTES_ENGINE_SELFTEST_STRICT=1`), it fails without them; elsewhere it passes
/// without running.
#[test]
fn mlucas_reports_through_the_fifo() {
    let libexec = engine::process::libexec_dir(Path::new("/app/libexec"));
    let build = if cfg!(target_arch = "aarch64") {
        MlucasBuild::Asimd
    } else {
        MlucasBuild::Sse2
    };
    let mlucas = Engine::Mlucas(build);
    if !Inventory::probe(&libexec).has(mlucas) {
        assert_ne!(
            std::env::var("CAUTES_ENGINE_SELFTEST_STRICT").as_deref(),
            Ok("1"),
            "{} is missing from {}",
            mlucas.program(),
            libexec.display()
        );
        return;
    }
    let cpu = CpuMask::current().unwrap().cpus().iter().next().unwrap();
    let bench = Bench::new();
    let workdir = bench.workdir("mlucas");
    let mut report = Report::create(workdir.join("report")).unwrap();
    let launch = Launch::new(
        GUARD,
        bench.lock(),
        &workdir,
        libexec.join(mlucas.program()),
    )
    .args([
        "-fft",
        "64",
        "-iters",
        "1000",
        "-cpu",
        &cpu.to_string(),
        "-shift",
        "0",
        "-loop",
        "1",
        "-report",
    ])
    .args([report.path()]);
    let mut guarded = ready(&launch);
    // Not read while it runs: a short run's reports fit in the FIFO.
    let ended = outcome(
        guarded
            .wait_end(&SystemClock::new(), Duration::from_secs(300))
            .unwrap(),
    );
    assert_eq!(ended.exit, Exit::Code(0));
    let events: Vec<mlucas::Event> = drain(&mut report)
        .lines()
        .filter_map(mlucas::parse_line)
        .collect();
    assert!(events.iter().any(mlucas::Event::is_verified), "{events:?}");
    assert!(!events.iter().any(mlucas::Event::is_failure), "{events:?}");
}

// The load pattern (docs/architecture.md, "Load pattern").

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// 100 ms of load, then the longest idle window: an engine started now is stopped for most of it.
fn long_idle() -> Schedule {
    Schedule::new(ms(100), schedule::MAX_IDLE).unwrap_or_else(|error| panic!("{error}"))
}

/// The state letter of `/proc/<pid>/stat`, `None` once the process is gone.
fn state(pid: i32) -> Option<String> {
    stat(pid).map(|fields| fields[0].clone())
}

fn engine_pid(guarded: &engine::process::Guarded) -> i32 {
    guarded
        .engine()
        .and_then(|pid| i32::try_from(pid).ok())
        .unwrap_or_else(|| panic!("no engine"))
}

/// Waits until `pid`'s state is `T` (`stopped`) or not.
fn wait_state(pid: i32, stopped: bool) {
    let clock = SystemClock::new();
    while state(pid).is_some_and(|letter| (letter == "T") != stopped) {
        assert!(clock.now() < BOUND, "{pid} never got stopped={stopped}");
        thread::sleep(ms(1));
    }
}

/// Reads the guard's lines until it ends: the lines, and how it ended.
fn lines_to_end(guarded: &mut engine::process::Guarded) -> (Vec<Status>, Ending) {
    let clock = SystemClock::new();
    let mut lines = Vec::new();
    loop {
        lines.extend(
            guarded
                .read()
                .unwrap_or_else(|error| panic!("read: {error}")),
        );
        if let Some(ending) = guarded
            .try_end()
            .unwrap_or_else(|error| panic!("end: {error}"))
        {
            lines.extend(guarded.read().unwrap_or_default());
            return (lines, ending);
        }
        assert!(clock.now() < BOUND * 2, "the guard did not end");
        thread::sleep(ms(5));
    }
}

/// Samples the engine's state in the middle of each window from the epoch until `until`: each
/// sample's phase and whether the engine read stopped.
fn sample(pid: i32, schedule: Schedule, epoch: Duration, until: Duration) -> Vec<(Phase, bool)> {
    let mut samples = Vec::new();
    loop {
        let since = schedule::now().saturating_sub(epoch);
        if since >= until {
            return samples;
        }
        let at = schedule.at(since);
        let window = match at.phase {
            Phase::Load => schedule.load(),
            Phase::Idle => schedule.idle(),
        };
        let middle = at.next_switch.saturating_sub(window / 2);
        if since < middle {
            thread::sleep(middle.saturating_sub(since));
            continue;
        }
        if let Some(letter) = state(pid) {
            samples.push((at.phase, letter == "T"));
        }
        thread::sleep(at.next_switch.saturating_sub(since) + ms(1));
    }
}

#[test]
fn under_a_load_pattern_the_engine_stops_in_each_idle_window_and_runs_in_each_load_window() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(300), ms(200)).unwrap();
    let epoch = schedule::now();
    let mut guarded = ready(
        &bench
            .launch("pattern", "exec sleep 100030")
            .load_idle(schedule, epoch),
    );
    let pid = engine_pid(&guarded);
    let samples = sample(pid, schedule, epoch, ms(2_000));
    assert!(samples.len() >= 6, "{samples:?}");
    assert!(
        samples
            .iter()
            .all(|(phase, stopped)| *stopped == (*phase == Phase::Idle)),
        "{samples:?}"
    );
    guarded.send(Control::Term(BOUND)).unwrap();
    let (lines, ending) = lines_to_end(&mut guarded);
    let ended = outcome(ending);
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(15), Cause::Term));
    assert!(!ended.switch_failed, "{ended:?}");
    let (first, last) = ended.windows.unwrap();
    assert_eq!(first, 0);
    assert!(last >= 2, "{ended:?}");
    let idle = lines
        .iter()
        .filter(|line| matches!(line, Status::Switched(Phase::Idle, _)))
        .count();
    let load = lines
        .iter()
        .filter(|line| matches!(line, Status::Switched(Phase::Load, _)))
        .count();
    assert!(idle >= 3 && load >= 2, "{lines:?}");
    assert!(bench.lock_free());
}

#[test]
fn a_launch_inside_an_idle_window_waits_for_the_next_load_window() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(400), ms(1_000)).unwrap();
    // 250 ms into the first idle window, which ends 750 ms from now.
    let epoch = schedule::now().saturating_sub(ms(650));
    let mut guarded = ready(
        &bench
            .launch("waits", "exec sleep 100031")
            .load_idle(schedule, epoch),
    );
    let started = schedule::now().saturating_sub(epoch);
    let at = schedule.at(started);
    assert_eq!((at.phase, at.window), (Phase::Load, 1), "{started:?}");
    guarded.send(Control::Kill).unwrap();
    let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND).unwrap());
    assert_eq!(ended.cause, Cause::Kill);
    assert!(!ended.switch_failed, "{ended:?}");
}

#[test]
fn a_stop_or_the_owner_s_exit_during_the_wait_starts_nothing() {
    let bench = Bench::new();
    let clock = SystemClock::new();
    let mut waiting = bench
        .launch("stopped", "touch started; exec sleep 100032")
        .load_idle(long_idle(), schedule::now().saturating_sub(ms(150)))
        .spawn()
        .unwrap();
    let group = group_of(&waiting);
    thread::sleep(ms(200));
    waiting.send(Control::Term(BOUND)).unwrap();
    let ending = waiting.wait_end(&clock, BOUND).unwrap();
    assert_eq!(ending, Ending::NotStarted(Failure::Stopped));
    assert_eq!(members(group), Vec::<i32>::new());
    assert!(!bench.directory.path().join("stopped/started").exists());

    // The owner goes while its guard waits.
    let owned = Bench::new();
    let directory = owned.directory.path();
    File::create(directory.join("idle")).unwrap();
    let mut helper = owner(directory, "guard");
    let guard: i32 = fs::read_to_string(directory.join("guard"))
        .unwrap()
        .parse()
        .unwrap();
    thread::sleep(ms(200));
    helper.kill().unwrap();
    helper.wait().unwrap();
    assert_gone(&[guard]);
    assert!(!directory.join("engine/started").exists());
    assert!(owned.lock_free());
}

#[test]
fn a_paused_engine_ends_on_term_within_the_grace_and_one_that_ignores_it_is_killed_after() {
    let bench = Bench::new();
    let clock = SystemClock::new();
    let mut paused = ready(
        &bench
            .launch("paused", "exec sleep 100033")
            .load_idle(long_idle(), schedule::now()),
    );
    wait_state(engine_pid(&paused), true);
    let asked = clock.now();
    paused.send(Control::Term(BOUND)).unwrap();
    let ended = outcome(paused.wait_end(&clock, BOUND).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(15), Cause::Term));
    assert!(clock.now().saturating_sub(asked) < ms(2_000));
    assert!(!ended.switch_failed, "{ended:?}");
    assert_eq!(ended.windows, Some((0, 0)));

    let mut stubborn = ready(
        &bench
            .launch("stubborn", "trap '' TERM; exec sleep 100034")
            .load_idle(long_idle(), schedule::now()),
    );
    wait_state(engine_pid(&stubborn), true);
    stubborn.send(Control::Term(ms(300))).unwrap();
    let ended = outcome(stubborn.wait_end(&clock, BOUND).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(9), Cause::Term));
    assert!(!ended.switch_failed, "{ended:?}");
}

/// Sleeps until `since` after `epoch`.
fn sleep_until(epoch: Duration, since: Duration) {
    thread::sleep(epoch.saturating_add(since).saturating_sub(schedule::now()));
}

#[test]
fn a_guard_left_out_by_the_scheduler_applies_the_phase_it_wakes_in() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(400), ms(400)).unwrap();
    // 100 ms of the first load window are left. The guard sleeps 150 ms after the spawn, which
    // takes it into the idle window, and 150 ms more before the switch it then makes.
    let epoch = schedule::now().saturating_sub(ms(300));
    let mut first = ready(
        &bench
            .launch("late", "exec sleep 100035")
            .load_idle(schedule, epoch)
            .hook(Hook::Delay(ms(150))),
    );
    let first_pid = engine_pid(&first);
    sleep_until(epoch, ms(750));
    let at = schedule.at(schedule::now().saturating_sub(epoch));
    assert_eq!((at.phase, at.window), (Phase::Idle, 0));
    assert_eq!(state(first_pid).as_deref(), Some("T"));
    // A second worker of the turn starts in that idle window: it waits for the next load window,
    // then follows the same schedule, as late as the first.
    let mut second = ready(
        &bench
            .launch("later", "exec sleep 100036")
            .load_idle(schedule, epoch)
            .hook(Hook::Delay(ms(150))),
    );
    let started = schedule.at(schedule::now().saturating_sub(epoch));
    assert_eq!((started.phase, started.window), (Phase::Load, 1));
    let second_pid = engine_pid(&second);
    // Both read 300 ms into each window of cycles 1 to 3, after the late switch.
    let mut read = Vec::new();
    loop {
        let since = schedule::now().saturating_sub(epoch);
        let at = schedule.at(since);
        if at.window > 3 {
            break;
        }
        let into = since.saturating_sub(at.next_switch.saturating_sub(ms(400)));
        if into >= ms(300) && into < ms(380) {
            for pid in [first_pid, second_pid] {
                assert_eq!(
                    state(pid).as_deref() == Some("T"),
                    at.phase == Phase::Idle,
                    "{pid} in {at:?}"
                );
            }
            read.push((at.phase, at.window));
            thread::sleep(ms(100));
        } else {
            thread::sleep(ms(5));
        }
    }
    assert_eq!(
        read,
        [
            (Phase::Load, 1),
            (Phase::Idle, 1),
            (Phase::Load, 2),
            (Phase::Idle, 2),
            (Phase::Load, 3),
            (Phase::Idle, 3),
        ]
    );
    for guarded in [&mut first, &mut second] {
        guarded.send(Control::Kill).unwrap();
        let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND).unwrap());
        assert!(!ended.switch_failed, "{ended:?}");
        assert!(ended.windows.is_some(), "{ended:?}");
    }
}

#[test]
fn a_stop_that_fails_ends_the_engine_as_a_failed_switch() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(200), ms(200)).unwrap();
    let mut guarded = ready(
        &bench
            .launch("refused", "exec sleep 100037")
            .load_idle(schedule, schedule::now())
            .hook(Hook::FailStop),
    );
    let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND).unwrap());
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(9), Cause::Kill));
    assert!(ended.switch_failed, "{ended:?}");
    assert_eq!(ended.windows, None);
    assert!(ended.ran < ms(1_000), "{ended:?}");
}

#[test]
fn a_resume_still_unconfirmed_when_term_arrives_is_a_failed_switch() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(2_000), ms(200)).unwrap();
    // The first load window ends 100 ms from now; the CONT that ends the idle after it is skipped.
    let epoch = schedule::now().saturating_sub(ms(1_900));
    let skipped = bench.directory.path().join("skipped");
    let mut guarded = ready(
        &bench
            .launch("unresumed", "exec sleep 100038")
            .load_idle(schedule, epoch)
            .hook(Hook::SkipResume(skipped.clone())),
    );
    let clock = SystemClock::new();
    while !skipped.exists() {
        assert!(clock.now() < BOUND, "the CONT was never skipped");
        thread::sleep(ms(1));
    }
    // A second into the load window: the engine is still stopped, its resume unconfirmed.
    thread::sleep(ms(1_000));
    let pid = engine_pid(&guarded);
    assert_eq!(state(pid).as_deref(), Some("T"));
    guarded.send(Control::Term(BOUND)).unwrap();
    let ended = outcome(guarded.wait_end(&clock, BOUND).unwrap());
    // The teardown resumed it, and it ended on SIGTERM as a running engine does.
    assert_eq!((ended.exit, ended.cause), (Exit::Signal(15), Cause::Term));
    assert!(ended.switch_failed, "{ended:?}");
    assert_eq!(ended.windows, Some((0, 0)));
}

#[test]
fn an_engine_that_ends_on_its_own_at_a_boundary_is_judged_by_its_exit_not_by_the_switch() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(300), ms(300)).unwrap();
    for (name, script, exit) in [
        ("exits", "sleep 0.3; exit 1", Exit::Code(1)),
        ("crashes", "sleep 0.3; kill -SEGV $$", Exit::Signal(11)),
    ] {
        // The STOP due at 300 ms is sent only once the engine has exited.
        let mut guarded = ready(
            &bench
                .launch(name, script)
                .load_idle(schedule, schedule::now())
                .hook(Hook::LateStop),
        );
        let ended = outcome(guarded.wait_end(&SystemClock::new(), BOUND).unwrap());
        assert_eq!((ended.exit, ended.cause), (exit, Cause::Engine), "{name}");
        assert!(!ended.switch_failed, "{name}: {ended:?}");
    }
}

#[test]
fn withheld_switch_lines_change_nothing_in_the_outcome() {
    let bench = Bench::new();
    let schedule = Schedule::new(ms(100), ms(100)).unwrap();
    let mut guarded = ready(
        &bench
            .launch("quiet", "exec sleep 100039")
            .load_idle(schedule, schedule::now())
            .hook(Hook::WithholdSwitchLines),
    );
    thread::sleep(ms(650));
    guarded.send(Control::Term(BOUND)).unwrap();
    let (lines, ending) = lines_to_end(&mut guarded);
    assert!(
        !lines
            .iter()
            .any(|line| matches!(line, Status::Switched(..))),
        "{lines:?}"
    );
    let ended = outcome(ending);
    assert!(!ended.switch_failed, "{ended:?}");
    let (first, last) = ended.windows.unwrap();
    assert!(first == 0 && last >= 2, "{ended:?}");
}
