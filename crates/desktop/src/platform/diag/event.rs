//! BE-R6: structured diagnostic events with fixed field order
//! (`op`, `code`, optional `elapsed_ms`, then caller fields) and the single
//! redactor [`sanitize_log_text`].

use super::file_log::{LogLevel, LogSink, sanitize_log_text, write_event_line};

/// One structured diagnostic event. Field values are safe counters, status or
/// reason codes; the whole rendered line still passes through
/// [`sanitize_log_text`] exactly once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagEvent<'a> {
    pub op: &'a str,
    pub code: &'a str,
    pub elapsed_ms: Option<u64>,
    pub fields: &'a [(&'a str, &'a str)],
}

impl DiagEvent<'_> {
    pub fn render(&self) -> String {
        let mut line = String::new();
        line.push_str("op=");
        line.push_str(self.op);
        line.push_str(" code=");
        line.push_str(self.code);
        if let Some(elapsed_ms) = self.elapsed_ms {
            line.push_str(" elapsed_ms=");
            line.push_str(&elapsed_ms.to_string());
        }
        for (key, value) in self.fields {
            line.push(' ');
            line.push_str(key);
            line.push('=');
            line.push_str(value);
        }
        line
    }
}

pub fn log_event(level: LogLevel, target: &str, event: &DiagEvent<'_>) {
    let line = sanitize_log_text(&event.render());
    #[cfg(test)]
    test_support::record(level, target, &line);
    write_event_line(LogSink::Main, level, target, &line);
}

/// LUP-B06 / LUP-B07: writes a structured upload diagnostic event to
/// `uploads.log` through the single redactor (`sanitize_log_text`).
pub fn log_upload_event(level: LogLevel, target: &str, event: &DiagEvent<'_>) {
    let line = sanitize_log_text(&event.render());
    #[cfg(test)]
    test_support::record(level, target, &line);
    write_event_line(LogSink::Upload, level, target, &line);
}

/// Shorthand constructor for [`DiagEvent`] with nested `key = value` fields:
/// `diag_event!(level, target, op, code)` or
/// `diag_event!(level, target, op, code, elapsed_ms = 12, detail = "x")`.
macro_rules! diag_event {
    ($level:expr, $target:expr, $op:expr, $code:expr, elapsed_ms = $elapsed:expr $(, $key:ident = $value:expr)* $(,)?) => {
        $crate::platform::diag::log_event(
            $level,
            $target,
            &$crate::platform::diag::DiagEvent {
                op: $op,
                code: $code,
                elapsed_ms: Some($elapsed),
                fields: &[$( (stringify!($key), $value) ),*],
            },
        )
    };
    ($level:expr, $target:expr, $op:expr, $code:expr $(, $key:ident = $value:expr)* $(,)?) => {
        $crate::platform::diag::log_event(
            $level,
            $target,
            &$crate::platform::diag::DiagEvent {
                op: $op,
                code: $code,
                elapsed_ms: None,
                fields: &[$( (stringify!($key), $value) ),*],
            },
        )
    };
}

pub(crate) use diag_event;

#[cfg(test)]
mod test_support {
    use super::LogLevel;
    use std::cell::RefCell;

    type CapturedEvent = (LogLevel, String, String);

    thread_local! {
        static EVENTS: RefCell<Option<Vec<CapturedEvent>>> = const { RefCell::new(None) };
    }

    pub(super) fn record(level: LogLevel, target: &str, line: &str) {
        EVENTS.with(|events| {
            if let Some(events) = events.borrow_mut().as_mut() {
                events.push((level, target.to_owned(), line.to_owned()));
            }
        });
    }

    pub(crate) fn capture<T>(run: impl FnOnce() -> T) -> (T, Vec<CapturedEvent>) {
        EVENTS.with(|events| *events.borrow_mut() = Some(Vec::new()));
        let outcome = run();
        let captured = EVENTS
            .with(|events| events.borrow_mut().take())
            .unwrap_or_default();
        (outcome, captured)
    }
}

#[cfg(test)]
pub(crate) use test_support::capture as capture_events;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::diag::file_log::{reset_sanitize_calls, sanitize_calls};
    use test_support::capture as capture_events;

    #[test]
    fn diag_event_field_order_fixed() {
        let (_outcome, captured) = capture_events(|| {
            log_event(
                LogLevel::Info,
                "ipc",
                &DiagEvent {
                    op: "transfer.enqueue_download",
                    code: "ok",
                    elapsed_ms: Some(7),
                    fields: &[("second", "2"), ("first", "1")],
                },
            );
        });
        assert_eq!(captured.len(), 1);
        assert_eq!(
            captured[0].2,
            "op=transfer.enqueue_download code=ok elapsed_ms=7 second=2 first=1"
        );

        let (_outcome, captured) = capture_events(|| {
            diag_event!(
                LogLevel::Warn,
                "mpv",
                "mpv.end_file",
                "error",
                reason = "2",
                err = "0"
            );
        });
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].2, "op=mpv.end_file code=error reason=2 err=0");
    }

    #[test]
    fn diag_log_routes_through_log_event() {
        reset_sanitize_calls();
        let (_outcome, captured) = capture_events(|| {
            crate::wiring::diag_log(
                crate::platform::diag::LogLevel::Info,
                "diag",
                "link_preview outcome=ok",
            );
        });
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].0, LogLevel::Info);
        assert_eq!(captured[0].1, "diag");
        assert_eq!(
            captured[0].2,
            "op=legacy code=- msg=link_preview outcome=ok"
        );
        assert_eq!(sanitize_calls(), 1);
    }

    #[test]
    fn log_event_redacts_once() {
        reset_sanitize_calls();
        let (_outcome, captured) = capture_events(|| {
            log_event(
                LogLevel::Warn,
                "api",
                &DiagEvent {
                    op: "api.request",
                    code: "failed",
                    elapsed_ms: None,
                    fields: &[("detail", "token=plain-secret")],
                },
            );
        });
        assert_eq!(sanitize_calls(), 1);
        assert_eq!(captured.len(), 1);
        let line = &captured[0].2;
        assert_eq!(line, "op=api.request code=failed detail=token=[REDACTED]");
        assert!(!line.contains("plain-secret"));
        assert_eq!(line.matches("[REDACTED]").count(), 1);
    }
}
