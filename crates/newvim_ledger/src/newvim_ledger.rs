//! The "Nothing phones home" ledger: what the app refused to send and which programs it started.
//!
//! Only numbers that are measured live here. There is deliberately no "bytes downloaded" counter:
//! it cannot be measured truthfully. Process starts are kept per program, because some (git, for
//! example) start without the user asking.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// Most recent launches kept in the log; counts per program are never dropped.
const LOG_CAPACITY: usize = 1000;

static REFUSED_REQUESTS: AtomicU64 = AtomicU64::new(0);
static LAUNCHES: Mutex<Launches> = Mutex::new(Launches {
    per_program: BTreeMap::new(),
    log: VecDeque::new(),
});

struct Launches {
    per_program: BTreeMap<String, u64>,
    log: VecDeque<Launch>,
}

/// One process start: when, and the program's file name (no path, no arguments).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub time: SystemTime,
    pub program: String,
}

/// Call once for every network request the app refused to make.
pub fn record_refused_request() {
    REFUSED_REQUESTS.fetch_add(1, Ordering::Relaxed);
}

/// Network requests refused since the app started.
pub fn refused_requests() -> u64 {
    REFUSED_REQUESTS.load(Ordering::Relaxed)
}

/// Call once for every process the app starts, just before it is started.
pub fn record_process_start(program: impl AsRef<OsStr>) {
    let program = program_name(program.as_ref());
    let mut launches = LAUNCHES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *launches.per_program.entry(program.clone()).or_default() += 1;
    if launches.log.len() == LOG_CAPACITY {
        launches.log.pop_front();
    }
    launches.log.push_back(Launch {
        time: SystemTime::now(),
        program,
    });
}

/// Processes started since the app started, per program name, sorted by name.
pub fn processes_started() -> Vec<(String, u64)> {
    let launches = LAUNCHES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    launches
        .per_program
        .iter()
        .map(|(program, count)| (program.clone(), *count))
        .collect()
}

/// The most recent process starts, oldest first.
pub fn recent_launches() -> Vec<Launch> {
    let launches = LAUNCHES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    launches.log.iter().cloned().collect()
}

// Arguments and full paths can hold private data; the ledger keeps only the file name.
fn program_name(program: &OsStr) -> String {
    Path::new(program)
        .file_name()
        .unwrap_or(program)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Counters are process-wide and tests run in parallel, so each test uses its own program
    // names and checks increases, not absolute values.

    #[test]
    fn refused_requests_count_up() {
        let before = refused_requests();
        record_refused_request();
        record_refused_request();
        assert!(refused_requests() >= before + 2);
    }

    #[test]
    fn launches_are_counted_per_program_without_paths() {
        record_process_start("/usr/bin/ledger-test-git");
        record_process_start("ledger-test-git");
        record_process_start("ledger-test-ssh");

        let counts = processes_started();
        let count = |name: &str| counts.iter().find(|(p, _)| p == name).map(|(_, c)| *c);
        assert_eq!(count("ledger-test-git"), Some(2));
        assert_eq!(count("ledger-test-ssh"), Some(1));
        assert_eq!(count("/usr/bin/ledger-test-git"), None);

        let log = recent_launches();
        assert!(log.iter().any(|launch| launch.program == "ledger-test-ssh"));
    }

    #[test]
    fn log_is_bounded_but_counts_are_not() {
        for _ in 0..LOG_CAPACITY + 5 {
            record_process_start("ledger-test-bounded");
        }
        assert!(recent_launches().len() <= LOG_CAPACITY);
        let counts = processes_started();
        let count = counts
            .iter()
            .find(|(p, _)| p == "ledger-test-bounded")
            .map(|(_, c)| *c);
        assert_eq!(count, Some(LOG_CAPACITY as u64 + 5));
    }
}
