// Spike tool, not part of the application. GPL-3.0-or-later.
//! Prototype of the native memory test engine: one mapping, one thread per CPU, tests that know
//! the value every word must hold, and no dependence on locking the memory. Events are written
//! to stdout as JSON, one per line.

mod patterns;
mod reference;
mod region;
mod report;
mod system;

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, thread};

use patterns::{BLOCK, TESTS, Test};
use region::Region;
use report::{Ctx, Shared, quoted};

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

const USAGE: &str = "\
ramspike [options]
  --size-mib N|auto    memory to test; auto leaves max(1 GiB, 10 % of RAM) of the available
                       memory alone (default: auto)
  --threads N          worker threads (default: one per CPU)
  --secs N             stop after N seconds
  --loops N            stop after N rounds of all tests (default: 1 when --secs is not given)
  --tests a,b          tests to run, in this order (default: all)
  --backend own|crate  own tests, or the tests of the memtest crate (default: own)
  --seed N             seed of the random data (default: from the clock)
  --hold-secs N        how long the hold test leaves the memory alone (default: 10)
  --max-swap-mib N     stop when more than this much of the tested memory is in swap
                       (default: 64)
  --max-psi N          stop when the memory pressure 'some avg10' exceeds N percent (default: 10)
  --max-errors N       stop after this many errors (default: 10000)
  --error-details N    print address and values of the first N errors only (default: 200)
  --no-lock            do not try to lock the memory
  --no-huge-pages      do not ask for transparent huge pages
Exit status: 0 pass, 1 errors found, 2 could not start, 3 stopped by swap or memory pressure.";

/// Set by SIGINT and SIGTERM.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

fn stop_on_signals() {
    let handler = on_signal as extern "C" fn(libc::c_int);
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe { libc::signal(signal, handler as *const () as libc::sighandler_t) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Size {
    Auto,
    Bytes(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Own,
    Crate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locking {
    Try,
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HugePages {
    Ask,
    Skip,
}

struct Options {
    size: Size,
    threads: usize,
    time_limit: Option<Duration>,
    loops: Option<u64>,
    tests: Vec<&'static Test>,
    backend: Backend,
    seed: u64,
    hold: Duration,
    max_swap_kb: u64,
    max_pressure: f64,
    max_errors: u64,
    error_details: u64,
    locking: Locking,
    huge_pages: HugePages,
}

fn find_test(name: &str) -> Result<&'static Test, String> {
    let known = || {
        TESTS
            .iter()
            .map(|test| test.name)
            .collect::<Vec<_>>()
            .join(", ")
    };
    TESTS
        .iter()
        .find(|test| test.name == name)
        .ok_or_else(|| format!("unknown test {name}; the tests are: {}", known()))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let mut options = Options {
        size: Size::Auto,
        threads: thread::available_parallelism().map_or(1, usize::from),
        time_limit: None,
        loops: None,
        tests: TESTS.iter().collect(),
        backend: Backend::Own,
        seed: clock.map_or(1, |since| since.as_nanos() as u64),
        hold: Duration::from_secs(10),
        max_swap_kb: 64 * KIB,
        max_pressure: 10.0,
        max_errors: 10_000,
        error_details: 200,
        locking: Locking::Try,
        huge_pages: HugePages::Ask,
    };
    while let Some(flag) = args.next() {
        if flag == "--no-lock" {
            options.locking = Locking::Skip;
            continue;
        }
        if flag == "--no-huge-pages" {
            options.huge_pages = HugePages::Skip;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || {
            value
                .parse::<u64>()
                .map_err(|_| format!("{flag}: not a number: {value}"))
        };
        match flag.as_str() {
            "--size-mib" if value == "auto" => options.size = Size::Auto,
            "--size-mib" => options.size = Size::Bytes(number()? * MIB),
            "--threads" => options.threads = number()?.max(1) as usize,
            "--secs" => options.time_limit = Some(Duration::from_secs(number()?)),
            "--loops" => options.loops = Some(number()?),
            "--tests" => {
                options.tests = value.split(',').map(find_test).collect::<Result<_, _>>()?
            }
            "--backend" => {
                options.backend = match value.as_str() {
                    "own" => Backend::Own,
                    "crate" => Backend::Crate,
                    _ => return Err(format!("{flag}: own or crate, not {value}")),
                };
            }
            "--seed" => options.seed = number()?,
            "--hold-secs" => options.hold = Duration::from_secs(number()?),
            "--max-swap-mib" => options.max_swap_kb = number()? * KIB,
            "--max-psi" => {
                options.max_pressure = value
                    .parse()
                    .map_err(|_| format!("{flag}: not a number: {value}"))?;
            }
            "--max-errors" => options.max_errors = number()?,
            "--error-details" => options.error_details = number()?,
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if options.time_limit.is_none() && options.loops.is_none() {
        options.loops = Some(1);
    }
    Ok(options)
}

/// How much to test when the user did not say: what is available, less a reserve for the
/// rest of the system, so that the test itself does not push the machine into swap.
fn auto_bytes(available_kb: u64, total_kb: u64) -> u64 {
    let reserve_kb = (total_kb / 10).max(GIB / KIB);
    available_kb.saturating_sub(reserve_kb) * KIB
}

fn own_worker(memory: &mut [u64], thread: usize, options: &Options, shared: &Shared) {
    for round in 0.. {
        if options.loops.is_some_and(|loops| round >= loops) {
            return;
        }
        for (index, test) in options.tests.iter().enumerate() {
            let position = (thread as u64) << 40 | round << 8 | index as u64;
            let seed = patterns::mix(options.seed, position);
            let mut ctx = Ctx::new(shared, thread, test.name, round, seed, options.hold);
            let started = Instant::now();
            if (test.run)(memory, &mut ctx).is_err() {
                return;
            }
            shared.test_done(thread, test.name, round, started.elapsed(), ctx.words);
        }
    }
}

/// Reports progress once a second until the workers end or something says stop. Returns why.
fn monitor(options: &Options, shared: &Shared, finished: &AtomicUsize) -> &'static str {
    let mut last = (shared.seconds(), shared.bytes_done());
    let mut huge_pages_kb = 0;
    for tick in 0u64.. {
        for _ in 0..20 {
            if finished.load(Ordering::Relaxed) == options.threads {
                return "complete";
            }
            if INTERRUPTED.load(Ordering::Relaxed) {
                return "interrupted";
            }
            thread::sleep(Duration::from_millis(50));
        }
        let now = (shared.seconds(), shared.bytes_done());
        let rate = (now.1 - last.1) as f64 / GIB as f64 / (now.0 - last.0);
        last = now;
        // Walking the page tables of a large mapping is not free, so not on every tick.
        if tick % 5 == 0 {
            huge_pages_kb = system::own_huge_pages_kb().unwrap_or(0);
        }
        let swap_kb = system::own_swap_kb().unwrap_or(0);
        let pressure = system::memory_pressure().unwrap_or(0.0);
        shared.emit(&format!(
            concat!(
                r#"{{"event":"progress","secs":{:.1},"gib":{:.1},"gib_per_sec":{:.2},"#,
                r#""errors":{},"swap_kb":{},"pressure":{:.2},"available_kb":{},"#,
                r#""huge_pages_kb":{}}}"#
            ),
            now.0,
            now.1 as f64 / GIB as f64,
            rate,
            shared.errors(),
            swap_kb,
            pressure,
            system::meminfo_kb("MemAvailable").unwrap_or(0),
            huge_pages_kb,
        ));
        if shared.errors() >= options.max_errors {
            return "too many errors";
        }
        if swap_kb > options.max_swap_kb {
            return "swapping";
        }
        if pressure > options.max_pressure {
            return "memory pressure";
        }
        if options
            .time_limit
            .is_some_and(|limit| now.0 >= limit.as_secs_f64())
        {
            return "time";
        }
    }
    unreachable!("the tick counter does not run out")
}

fn run(options: &Options) -> Result<ExitCode, String> {
    let total_kb = system::meminfo_kb("MemTotal").ok_or("cannot read MemTotal")?;
    let bytes = match options.size {
        Size::Bytes(bytes) => bytes,
        Size::Auto => {
            let available_kb =
                system::meminfo_kb("MemAvailable").ok_or("cannot read MemAvailable")?;
            auto_bytes(available_kb, total_kb)
        }
    };
    let bytes = usize::try_from(bytes).map_err(|_| "size too large")?;
    let words_per_thread = bytes / size_of::<u64>() / options.threads / BLOCK * BLOCK;
    if words_per_thread < 2 * BLOCK {
        return Err(format!(
            "{bytes} bytes are too few for {} threads",
            options.threads
        ));
    }
    let bytes = words_per_thread * options.threads * size_of::<u64>();

    let mut region =
        Region::new(bytes).map_err(|error| format!("cannot map {bytes} bytes: {error}"))?;
    if options.huge_pages == HugePages::Ask {
        region.advise_huge_pages();
    }
    let locked = match options.locking {
        Locking::Skip => "not tried".to_owned(),
        Locking::Try => region
            .lock()
            .map_or_else(|error| format!("no: {error}"), |()| "yes".into()),
    };
    let oom_victim = system::prefer_as_oom_victim();
    stop_on_signals();

    let shared = Shared::new(options.error_details);
    let tests: Vec<String> = match options.backend {
        Backend::Own => options.tests.iter().map(|test| quoted(test.name)).collect(),
        Backend::Crate => reference::test_names()
            .iter()
            .map(|name| quoted(name))
            .collect(),
    };
    shared.emit(&format!(
        concat!(
            r#"{{"event":"start","backend":"{}","bytes":{},"threads":{},"region_start":"{:#x}","#,
            r#""locked":{},"oom_victim":{},"mem_total_kb":{},"coverage":{:.3},"seed":{},"#,
            r#""tests":[{}]}}"#
        ),
        if options.backend == Backend::Own {
            "own"
        } else {
            "crate"
        },
        region.bytes(),
        options.threads,
        region.start(),
        quoted(&locked),
        oom_victim,
        total_kb,
        region.bytes() as f64 / (total_kb * KIB) as f64,
        options.seed,
        tests.join(","),
    ));

    let finished = AtomicUsize::new(0);
    let reason = thread::scope(|scope| {
        let chunks = region.as_mut_slice().chunks_exact_mut(words_per_thread);
        for (thread, chunk) in chunks.enumerate() {
            let (shared, finished) = (&shared, &finished);
            scope.spawn(move || {
                match options.backend {
                    Backend::Own => own_worker(chunk, thread, options, shared),
                    Backend::Crate => reference::worker(chunk, thread, options.loops, shared),
                }
                finished.fetch_add(1, Ordering::Relaxed);
            });
        }
        let reason = monitor(options, &shared, &finished);
        shared.request_stop();
        reason
    });

    let errors = shared.errors();
    let (result, code) = match reason {
        _ if errors > 0 => ("fail", 1),
        "swapping" | "memory pressure" => ("aborted", 3),
        _ => ("pass", 0),
    };
    let flipped_bits: Vec<String> = shared
        .flipped_bits()
        .iter()
        .map(|(bit, count)| format!("[{bit},{count}]"))
        .collect();
    let gib = shared.bytes_done() as f64 / GIB as f64;
    shared.emit(&format!(
        concat!(
            r#"{{"event":"end","result":"{}","reason":"{}","secs":{:.1},"gib":{:.1},"#,
            r#""gib_per_sec":{:.2},"errors":{},"flipped_bits":[{}],"huge_pages_kb":{},"#,
            r#""swap_kb":{}}}"#
        ),
        result,
        reason,
        shared.seconds(),
        gib,
        gib / shared.seconds(),
        errors,
        flipped_bits.join(","),
        system::own_huge_pages_kb().unwrap_or(0),
        system::own_swap_kb().unwrap_or(0),
    ));
    Ok(ExitCode::from(code))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match parse(args.into_iter()).and_then(|options| run(&options)) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("ramspike: {message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|&arg| arg.to_owned()))
    }

    #[test]
    fn one_round_of_every_test_by_default() {
        let options = options(&[]).expect("no arguments are valid");
        assert_eq!(options.loops, Some(1));
        assert_eq!(options.tests.len(), TESTS.len());
        assert_eq!(options.size, Size::Auto);
    }

    #[test]
    fn a_time_limit_removes_the_default_round_limit() {
        let options = options(&["--secs", "30", "--size-mib", "64"]).expect("valid arguments");
        assert_eq!(options.loops, None);
        assert_eq!(options.time_limit, Some(Duration::from_secs(30)));
        assert_eq!(options.size, Size::Bytes(64 * MIB));
    }

    #[test]
    fn tests_keep_the_requested_order() {
        let options = options(&["--tests", "hold,random"]).expect("valid arguments");
        let names: Vec<&str> = options.tests.iter().map(|test| test.name).collect();
        assert_eq!(names, ["hold", "random"]);
    }

    #[test]
    fn bad_arguments_are_refused() {
        assert!(options(&["--tests", "nope"]).is_err());
        assert!(options(&["--size-mib"]).is_err());
        assert!(options(&["--size-mib", "lots"]).is_err());
        assert!(options(&["--frobnicate", "1"]).is_err());
    }

    #[test]
    fn auto_size_leaves_a_reserve() {
        let gib_kb = GIB / KIB;
        // 64 GiB machine, 40 GiB available: the reserve is 10 % of the total.
        assert_eq!(
            auto_bytes(40 * gib_kb, 64 * gib_kb),
            (40 * gib_kb - 64 * gib_kb / 10) * KIB
        );
        // 4 GiB machine: the reserve is 1 GiB.
        assert_eq!(auto_bytes(3 * gib_kb, 4 * gib_kb), 2 * GIB);
        // Less available than the reserve: nothing to test.
        assert_eq!(auto_bytes(gib_kb / 2, 4 * gib_kb), 0);
    }
}
