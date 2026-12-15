use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

const PREFIX: &str = "seriesemuxs-play-";
const MAX_BYTES: usize = 8 * 1024 * 1024;
// The GPU report contains forty pass rows plus thirty pixel-program rows.
const MAX_LINE: usize = 16 * 1024;
const KEEP: usize = 5;
const CAPPED: &str = "\n[diagnostics] Log size limit reached; further events were not saved.\n";
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static LOG_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Logging failure must never prevent the original engine from starting.
/// The writer has a bounded queue; the render threads never wait for disk I/O.
pub fn BeginSession() -> Option<PathBuf> {
    LOG_PATH
        .get_or_init(|| {
            let dir = crate::System::AppPaths::Root()?.join("diagnostics");
            std::fs::create_dir_all(&dir).ok()?;
            let path = dir.join(format!("{PREFIX}{}-{}.log", super::StampNow(), std::process::id()));
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path).ok()?;
            let header = format!(
                "SeriesEMUXS diagnostics v1\nUTC start: {}\nProcess: {}\n\
             GPU timestamps requested: {}\n\
             This log reports resource/memory state; it does not identify an affected draw by itself.\n",
                super::StampNow(),
                std::process::id(),
                marker_exists(),
            );
            file.write_all(header.as_bytes()).ok()?;
            file.flush().ok()?;
            let (send, receive) = mpsc::sync_channel::<String>(256);
            let worker = std::thread::Builder::new()
                .name("SeriesEMUXS diagnostics".into())
                .spawn(move || {
                    let mut written = header.len();
                    while let Ok(line) = receive.recv() {
                        let dropped = DROPPED.swap(0, Ordering::Relaxed);
                        if dropped != 0
                            && !write_line(
                                &mut file,
                                &mut written,
                                &format!("[diagnostics] Dropped {dropped} events because the queue was full.\n"),
                                MAX_BYTES,
                            )
                            .unwrap_or(false)
                        {
                            break;
                        }
                        if !write_line(&mut file, &mut written, &line, MAX_BYTES).unwrap_or(false) {
                            break;
                        }
                    }
                    let _ = file.flush();
                    ACTIVE.store(false, Ordering::Release);
                });
            if worker.is_err() {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            let logger = SessionSubscriber {
                send,
                since: Instant::now(),
                next_span: AtomicU64::new(1),
            };
            if tracing::subscriber::set_global_default(logger).is_err() {
                // The failed installation drops the last sender. Let the worker close
                // its file before removing our unused log (also works on Windows).
                if let Ok(worker) = worker {
                    let _ = worker.join();
                }
                let _ = std::fs::remove_file(&path);
                return None;
            }
            ACTIVE.store(true, Ordering::Release);
            prune(&dir, &path);
            Some(path)
        })
        .clone()
}

pub fn IsActive() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

fn marker_exists() -> bool {
    crate::System::AppPaths::ConfigFile("seriesemuxs-gpu-times.enable").is_some_and(|p| p.is_file())
}

/// Explicitly opt in to the engine's existing per-pass GPU timestamp collector.
/// This stays fixed for the session so in-flight query batches remain valid.
pub fn GpuTimesRequested() -> bool {
    static REQUESTED: OnceLock<bool> = OnceLock::new();
    *REQUESTED.get_or_init(|| IsActive() && marker_exists())
}

fn prune(dir: &Path, current: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut previous: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p != current
                && p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(".log"))
        })
        .collect();
    previous.sort();
    previous.reverse();
    for old in previous.into_iter().skip(KEEP - 1) {
        let _ = std::fs::remove_file(old);
    }
}

fn write_line(file: &mut File, written: &mut usize, line: &str, limit: usize) -> io::Result<bool> {
    let bytes = if written.saturating_add(line.len()).saturating_add(CAPPED.len()) > limit {
        CAPPED.as_bytes()
    } else {
        line.as_bytes()
    };
    if written.saturating_add(bytes.len()) <= limit {
        file.write_all(bytes)?;
        *written += bytes.len();
        file.flush()?;
    }
    Ok(bytes != CAPPED.as_bytes())
}

/// Retain only a bounded UTF-8 prefix even if a diagnostic field is very large.
struct Line(String);
impl fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut end = s.len().min(MAX_LINE.saturating_sub(self.0.len()));
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        self.0.push_str(&s[..end]);
        Ok(())
    }
}
impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let _ = write!(self, " {}={value:?}", field.name());
    }
}

fn included(metadata: &Metadata<'_>) -> bool {
    if *metadata.level() <= Level::INFO {
        return true;
    }
    // These existing reports are aggregated, rather than per-draw messages.
    *metadata.level() == Level::DEBUG
        && [
            "SeriesEmuCore::Graphics::Host::MeterMethods",
            "SeriesEmuCore::Graphics::Host::HostMethodsSteps",
            "SeriesEmuCore::Graphics::MemoryManagement::CardZones",
            "SeriesEmuCore::Graphics::Resources::Descriptor::Stage::Ways",
        ]
        .iter()
        .any(|p| metadata.target().starts_with(p))
}

struct SessionSubscriber {
    send: mpsc::SyncSender<String>,
    since: Instant,
    next_span: AtomicU64,
}
impl Subscriber for SessionSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        included(metadata)
    }
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> tracing::subscriber::Interest {
        if included(metadata) {
            tracing::subscriber::Interest::always()
        } else {
            tracing::subscriber::Interest::never()
        }
    }
    fn max_level_hint(&self) -> Option<tracing::metadata::LevelFilter> {
        Some(tracing::metadata::LevelFilter::DEBUG)
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        if !IsActive() || !included(event.metadata()) {
            return;
        }
        let mut line = Line(String::with_capacity(256));
        let _ = write!(
            line,
            "{:.3} {} {}",
            self.since.elapsed().as_secs_f64(),
            event.metadata().level(),
            event.metadata().target()
        );
        event.record(&mut line);
        if line.0.len() >= MAX_LINE - 4 {
            line.0.push_str(" [field data truncated]");
        }
        line.0.push('\n');
        if let Err(mpsc::TrySendError::Full(_)) = self.send.try_send(line.0) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod Tests {
    use super::*;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    fn directory() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "seriesemuxs-log-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    #[test]
    fn LogIsBoundedAndPreservesCompletedLines() {
        let dir = directory();
        let path = dir.join("test.log");
        let mut file = File::create(&path).unwrap();
        let mut written = 0;
        assert!(write_line(&mut file, &mut written, "first event\n", 128).unwrap());
        assert!(!write_line(&mut file, &mut written, &"x".repeat(200), 128).unwrap());
        drop(file);
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.starts_with("first event\n"));
        assert!(contents.ends_with(CAPPED));
        assert!(contents.len() <= 128);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn RetentionKeepsCurrentAndUnrelatedFiles() {
        let dir = directory();
        let current = dir.join(format!("{PREFIX}000.log"));
        std::fs::write(&current, "current").unwrap();
        for i in 1..10 {
            std::fs::write(dir.join(format!("{PREFIX}{i:03}.log")), "old").unwrap();
        }
        let unrelated = dir.join("notes.txt");
        std::fs::write(&unrelated, "keep").unwrap();
        prune(&dir, &current);
        assert!(current.is_file());
        assert!(unrelated.is_file());
        assert!(dir.join(format!("{PREFIX}009.log")).is_file());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP + 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn LongUnicodeFieldsStayBoundedAndValid() {
        let mut line = Line(String::new());
        write!(&mut line, "{}", "\u{1f6a4}".repeat(MAX_LINE)).unwrap();
        assert!(line.0.len() <= MAX_LINE);
        assert!(std::str::from_utf8(line.0.as_bytes()).is_ok());
    }
    #[test]
    fn SubscriberDropsEventsWhenQueueIsFull() {
        let (send, receive) = mpsc::sync_channel(1);
        let logger = SessionSubscriber {
            send,
            since: Instant::now(),
            next_span: AtomicU64::new(1),
        };
        let was_active = ACTIVE.swap(true, Ordering::AcqRel);
        let before = DROPPED.load(Ordering::Relaxed);
        tracing::subscriber::with_default(logger, || {
            tracing::info!("first event");
            tracing::info!("second event");
        });
        ACTIVE.store(was_active, Ordering::Release);
        assert!(receive.recv().unwrap().contains("first event"));
        assert!(receive.try_recv().is_err());
        assert_eq!(DROPPED.load(Ordering::Relaxed), before + 1);
    }
    #[test]
    fn SubscriberFiltersDrawDebugButKeepsAggregatedReports() {
        let (send, receive) = mpsc::sync_channel(8);
        let logger = SessionSubscriber {
            send,
            since: Instant::now(),
            next_span: AtomicU64::new(1),
        };
        let was_active = ACTIVE.swap(true, Ordering::AcqRel);
        tracing::subscriber::with_default(logger, || {
            tracing::debug!(target: "SeriesEmuCore::Graphics::Commands::Draw", "discard this draw event");
            tracing::debug!(target: "SeriesEmuCore::Graphics::Host::MeterMethods", "aggregate report");
            tracing::info!(answer = 42, "keep this information");
        });
        ACTIVE.store(was_active, Ordering::Release);
        let lines: Vec<_> = receive.try_iter().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("aggregate report"));
        assert!(lines[1].contains("answer=42"));
    }
    #[test]
    fn LargeTimingReportRetainsItsPixelProgramTail() {
        let (send, receive) = mpsc::sync_channel(1);
        let logger = SessionSubscriber {
            send,
            since: Instant::now(),
            next_span: AtomicU64::new(1),
        };
        let was_active = ACTIVE.swap(true, Ordering::AcqRel);
        let report = format!(
            "{} final-pixel-program",
            "draws: 0123456789abcdef + fedcba9876543210 0.123 (2.0, 0.456); ".repeat(120)
        );
        assert!(report.len() > 4096);
        tracing::subscriber::with_default(logger, || tracing::info!("{report}"));
        ACTIVE.store(was_active, Ordering::Release);
        let saved = receive.recv().unwrap();
        assert!(saved.contains("final-pixel-program"));
        assert!(!saved.contains("[field data truncated]"));
    }
}
