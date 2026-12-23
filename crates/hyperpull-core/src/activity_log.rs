use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_EVENTS: usize = 500;

#[derive(Debug, Clone, Serialize)]
pub struct ActivityEvent {
    pub seq: u64,
    pub timestamp_unix: u64,
    pub level: String,    // "INFO" | "OK" | "WARN" | "ERR"
    pub category: String, // "ENGINE" | "RETRY" | "H2_FALLBACK" | "WATCH" | "RSS" | "SYSTEM"
    pub message: String,
}

pub struct ActivityLog {
    next_seq: AtomicU64,
    events: Mutex<VecDeque<ActivityEvent>>,
}

static GLOBAL_ACTIVITY_LOG: OnceLock<ActivityLog> = OnceLock::new();

pub fn activity_log() -> &'static ActivityLog {
    GLOBAL_ACTIVITY_LOG.get_or_init(ActivityLog::new)
}

impl ActivityLog {
    pub fn new() -> Self {
        Self {
            next_seq: AtomicU64::new(1),
            events: Mutex::new(VecDeque::with_capacity(MAX_LOG_EVENTS)),
        }
    }

    pub fn record(&self, level: &str, category: &str, message: impl Into<String>) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let clean_msg: String = message.into().chars().take(280).collect();
        let ev = ActivityEvent {
            seq,
            timestamp_unix: ts,
            level: level.to_ascii_uppercase(),
            category: category.to_ascii_uppercase(),
            message: clean_msg,
        };
        let mut guard = self.events.lock();
        if guard.len() >= MAX_LOG_EVENTS {
            guard.pop_front();
        }
        guard.push_back(ev);
    }

    pub fn list(&self, level_filter: Option<&str>, limit: usize) -> Vec<ActivityEvent> {
        let cap = limit.clamp(1, MAX_LOG_EVENTS);
        let lvl = level_filter
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty() && s != "ALL");
        let guard = self.events.lock();
        guard
            .iter()
            .rev()
            .filter(|e| lvl.as_ref().map(|f| &e.level == f).unwrap_or(true))
            .take(cap)
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        self.events.lock().clear();
    }

    pub fn export_text(&self) -> String {
        let guard = self.events.lock();
        let mut out = String::from("# HyperPull Engine Activity & Event Log\r\n");
        for e in guard.iter() {
            out.push_str(&format!(
                "[{}] [{}] [{}] #{}: {}\r\n",
                e.timestamp_unix, e.level, e.category, e.seq, e.message
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_activity_log_ring_buffer_and_filter() {
        let log = ActivityLog::new();
        for i in 0..520u32 {
            let lvl = if i % 10 == 0 { "ERR" } else { "INFO" };
            log.record(lvl, "ENGINE", format!("event {i}"));
        }
        let all = log.list(None, 500);
        assert_eq!(all.len(), MAX_LOG_EVENTS);
        assert_eq!(all[0].message, "event 519");

        let errs = log.list(Some("err"), 100);
        assert!(!errs.is_empty());
        assert!(errs.iter().all(|e| e.level == "ERR"));
    }

    #[test]
    fn test_activity_log_export_and_clear() {
        let log = ActivityLog::new();
        log.record("OK", "RSS", "Queued episode 12");
        let txt = log.export_text();
        assert!(txt.contains("[OK] [RSS] #1: Queued episode 12"));
        log.clear();
        assert!(log.list(None, 50).is_empty());
    }
}
