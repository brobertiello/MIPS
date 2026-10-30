//! Live checking: assembling the source in the background while it is edited (WA §2.3).
//!
//! Each frame the shell calls [`LiveChecker::tick`] (through
//! `Document::tick_live_check`). 350 ms after the last change of the
//! document's revision (or of the options it is checked with), the text is
//! assembled on a worker thread and the lints run on the result. One job runs
//! at a time; a newer revision waiting for it replaces any older one that was
//! waiting, so the latest wins. Results carry the revision they were computed
//! for, land in `doc.live`, and stay visible until a newer result replaces
//! them. An assembly of the current revision (the shell copies its report into
//! `doc.live`) counts as a check, so no duplicate job runs.

use crate::build_report::LiveState;
use crate::document::Document;
use crate::lints;
use mips_core::AsmOptions;
use mips_core::assembler::assemble_report;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime};

/// Seconds after the last edit before the text is checked.
pub const DEBOUNCE_SECS: f64 = 0.35;

/// How often the shell looks for a finished check while one runs.
const POLL: Duration = Duration::from_millis(30);

/// What a check result was computed for: the revision, the options and
/// whether the lints ran (`settings.lint_hints`).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveKey {
    pub revision: u64,
    pub opts: AsmOptions,
    pub lints: bool,
}

/// A check to run: the text of one revision of one document.
#[derive(Debug)]
struct Job {
    doc: u64,
    key: LiveKey,
    text: String,
}

/// A finished check.
#[derive(Debug)]
struct Done {
    doc: u64,
    key: LiveKey,
    live: LiveState,
    thread: ThreadId,
}

/// The worker thread's channels. The thread ends when the checker is dropped.
#[derive(Debug)]
struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

/// Where jobs run.
#[derive(Debug, Default, PartialEq, Eq)]
enum Mode {
    /// On a worker thread (the app).
    #[default]
    Thread,
    /// On the calling thread, at once (tests).
    Inline,
    /// Kept until the test runs them ([`LiveChecker::finish_running`]).
    #[cfg(test)]
    Held,
}

/// Debounces edits and checks the newest revision on a worker thread.
#[derive(Debug, Default)]
pub struct LiveChecker {
    mode: Mode,
    worker: Option<Worker>,
    /// The document and key seen last, and when (`now`) that changed.
    seen: Option<(u64, LiveKey)>,
    changed_at: f64,
    /// The job on the worker.
    running: Option<(u64, LiveKey)>,
    /// The newest job waiting for the running one.
    queued: Option<Job>,
    /// A job whose worker died: not tried again until the text changes.
    failed: Option<(u64, LiveKey)>,
    /// Jobs started so far.
    started: u64,
    /// The thread that ran the last finished job.
    last_thread: Option<ThreadId>,
    /// Held jobs (tests).
    #[cfg(test)]
    held: Option<Job>,
}

impl LiveChecker {
    /// A checker with a worker thread (started with the first job).
    pub fn new() -> Self {
        Self::default()
    }

    /// A checker that runs its jobs synchronously (tests).
    pub fn new_inline() -> Self {
        Self { mode: Mode::Inline, ..Self::default() }
    }

    /// Advance: collect a finished check, and start one when the document
    /// changed at least [`DEBOUNCE_SECS`] ago and has no results for its
    /// current revision and options. `enabled` is false while live checking
    /// is off or the program runs (results already on their way still land).
    /// Returns when to call again (`None`: nothing to wait for).
    pub fn tick(&mut self, doc: &mut Document, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration> {
        self.collect(doc);
        let key = LiveKey { revision: doc.revision, opts: opts.clone(), lints: doc.lint_hints() };
        let current = (doc.id, key);
        if self.seen.as_ref() != Some(&current) {
            self.seen = Some(current.clone());
            self.changed_at = now;
        }
        let checked = doc.live_key() == Some(&current.1);
        let on_its_way = self.running.as_ref() == Some(&current)
            || self.queued.as_ref().is_some_and(|j| j.doc == current.0 && j.key == current.1)
            || self.failed.as_ref() == Some(&current);
        let mut wait = None;
        if enabled && !checked && !on_its_way {
            let left = DEBOUNCE_SECS - (now - self.changed_at);
            if left > 0.0 {
                wait = Some(Duration::from_secs_f64(left));
            } else {
                let (doc_id, key) = current;
                self.submit(Job { doc: doc_id, key, text: doc.text.clone() }, doc);
            }
        }
        let busy = self.running.is_some() || self.queued.is_some();
        doc.live.pending = busy || wait.is_some();
        if busy && self.mode == Mode::Thread { Some(wait.map_or(POLL, |w| w.min(POLL))) } else { wait }
    }

    /// Jobs started so far (an assembly of the current revision starts none).
    pub fn jobs_started(&self) -> u64 {
        self.started
    }

    /// The thread that ran the last finished check.
    pub fn last_job_thread(&self) -> Option<ThreadId> {
        self.last_thread
    }

    /// Whether a check runs or waits to run.
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.queued.is_some()
    }

    /// Run `job` now, hand it to the worker, or queue it behind the running one.
    fn submit(&mut self, job: Job, doc: &mut Document) {
        if self.running.is_some() {
            // The latest wins: an older waiting job is dropped.
            self.queued = Some(job);
            return;
        }
        self.started += 1;
        match self.mode {
            Mode::Inline => {
                let done = run(job);
                self.apply(done, doc);
            }
            #[cfg(test)]
            Mode::Held => {
                self.running = Some((job.doc, job.key.clone()));
                self.held = Some(job);
            }
            Mode::Thread => {
                let ident = (job.doc, job.key.clone());
                if self.worker.is_none() {
                    self.worker = spawn();
                }
                match &self.worker {
                    Some(w) => match w.jobs.send(job) {
                        Ok(()) => self.running = Some(ident),
                        Err(_) => {
                            self.worker = None;
                            self.failed = Some(ident);
                        }
                    },
                    // No thread could be started: check on this thread instead.
                    None => {
                        let done = run(job);
                        self.apply(done, doc);
                    }
                }
            }
        }
    }

    /// Take a finished check from the worker, then start the queued one.
    fn collect(&mut self, doc: &mut Document) {
        let Some(worker) = &self.worker else { return };
        match worker.done.try_recv() {
            Ok(done) => {
                self.running = None;
                self.apply(done, doc);
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                // The worker died (a panic while checking): do not retry that text.
                self.worker = None;
                self.failed = self.running.take();
            }
        }
        if let Some(job) = self.queued.take() {
            self.submit(job, doc);
        }
    }

    /// Show a result unless a newer one is already shown.
    fn apply(&mut self, done: Done, doc: &mut Document) {
        self.last_thread = Some(done.thread);
        let newer_shown = doc.live_checked_at().is_some() && doc.live.revision > done.key.revision;
        if done.doc == doc.id && !newer_shown {
            doc.set_live(done.live, done.key, SystemTime::now());
        }
    }

    /// Finish the held job on this thread, then start the queued one (tests).
    #[cfg(test)]
    fn finish_running(&mut self, doc: &mut Document) {
        let job = self.held.take().expect("a held job");
        self.running = None;
        let done = run(job);
        self.apply(done, doc);
        if let Some(job) = self.queued.take() {
            self.submit(job, doc);
        }
    }
}

/// Start the worker thread.
fn spawn() -> Option<Worker> {
    let (jobs, job_rx) = mpsc::channel::<Job>();
    let (done_tx, done) = mpsc::channel::<Done>();
    std::thread::Builder::new()
        .name("mips-live-check".into())
        .spawn(move || {
            for job in job_rx {
                if done_tx.send(run(job)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Worker { jobs, done })
}

/// Check one revision: assemble it and run the lints on the result.
fn run(job: Job) -> Done {
    let started = Instant::now();
    let report = assemble_report(&job.text, &job.key.opts);
    let took = started.elapsed();
    let names = lints::doc_names(&job.text);
    let lints = lints::run(&job.text, &names, report.program.as_ref(), job.key.opts.delay_slots, job.key.lints);
    let live = LiveState {
        revision: job.key.revision,
        diagnostics: report.diagnostics,
        files: report.files,
        symbols: report.symbols,
        lints,
        took,
        pending: false,
    };
    Done { doc: job.doc, key: job.key, live, thread: std::thread::current().id() }
}

#[cfg(test)]
mod tests;
