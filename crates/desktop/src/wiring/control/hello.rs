//! Control-pipe handshake (CLI-R12): validates protocol version and answers
//! with the app version and a random per-start instance id.

use std::time::Duration;

use mypikpak_domain::control::{
    AppFrame, AppHello, ClientFrame, ClientHello, ControlError, ControlErrorCode, ControlOutcome,
    ControlReply, PROTOCOL_VERSION,
};

#[cfg(windows)]
use crate::platform::control_pipe::Connection;
use crate::platform::diag::{DiagEvent, LogLevel, log_event};

/// Generates a random instance id for one start of the app (CLI-R12).
/// Returns `None` when no random bytes are available.
// reuse-ignore: delegates random CLI instance id to platform::token::confirmation_token (BE-R7)
pub fn new_instance_id() -> Option<String> {
    crate::platform::token::confirmation_token()
}

/// Returns a non-empty instance id from `source`, or logs one warning and
/// returns `None` so the control gate stays closed (CLI-R12).
// reuse-ignore: CLI-R12 refuses to open the control pipe without a random instance id
pub fn require_instance_id(source: impl FnOnce() -> Option<String>) -> Option<String> {
    match source() {
        Some(id) if !id.is_empty() => Some(id),
        _ => {
            log_event(
                LogLevel::Warn,
                "control",
                &DiagEvent {
                    op: "control.gate.start",
                    code: "no_random_id",
                    elapsed_ms: None,
                    fields: &[],
                },
            );
            None
        }
    }
}

/// Validates a client's hello against `PROTOCOL_VERSION`.
/// Returns `Ok(app_hello)` on match or `Err(reply)` with `version_mismatch`.
// reuse-ignore: builds AppHello or a version_mismatch reply; AppHello is the serde type of that answer
pub fn answer_hello(
    hello: &ClientHello,
    app_version: &str,
    instance: &str,
) -> Result<AppHello, Box<ControlReply>> {
    if hello.protocol != PROTOCOL_VERSION {
        return Err(Box::new(ControlReply {
            account: None,
            outcome: ControlOutcome::Error(ControlError::new(
                ControlErrorCode::VersionMismatch,
                format!(
                    "Control protocol {} does not match app protocol {}.",
                    hello.protocol, PROTOCOL_VERSION
                ),
                "Update the command-line tool and the app to the same version.",
            )),
        }));
    }
    Ok(AppHello {
        protocol: PROTOCOL_VERSION,
        app_version: app_version.to_owned(),
        instance: instance.to_owned(),
    })
}

/// Runs the hello handshake on a connected pipe.
/// Returns `true` when the client may proceed to send a request.
#[cfg(windows)]
// reuse-ignore: hello then request on one connection; ControlConnectionHandler::handle owns the rest of the command
pub async fn handshake(
    connection: &mut Connection,
    app_version: &str,
    instance: &str,
    timeout: Duration,
) -> bool {
    let frame: ClientFrame = match connection.read(timeout).await {
        Ok(frame) => frame,
        Err(_) => return false,
    };
    let hello = match frame {
        ClientFrame::Hello(hello) => hello,
        ClientFrame::Request(_) => {
            let reply = AppFrame::Reply(ControlReply {
                account: None,
                outcome: ControlOutcome::Error(ControlError::new(
                    ControlErrorCode::Usage,
                    "Expected a hello frame before any request.",
                    "Reconnect with a compatible command-line client.",
                )),
            });
            let _ = connection.write(&reply).await;
            return false;
        }
    };
    match answer_hello(&hello, app_version, instance) {
        Ok(app_hello) => connection.write(&AppFrame::Hello(app_hello)).await.is_ok(),
        Err(reply) => {
            let _ = connection.write(&AppFrame::Reply(*reply)).await;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r12_another_protocol_is_refused() {
        let hello = ClientHello {
            protocol: PROTOCOL_VERSION.saturating_add(1),
            client_version: "0.0.0".into(),
        };
        let reply = answer_hello(&hello, "0.13.0", "inst-a").expect_err("must refuse");
        match reply.outcome {
            ControlOutcome::Error(error) => {
                assert_eq!(error.code, ControlErrorCode::VersionMismatch);
            }
            ControlOutcome::Data(_) => panic!("expected error reply"),
        }
    }

    #[test]
    fn cli_r12_matching_protocol_answers_with_instance_and_version() {
        let id_a = new_instance_id().expect("random instance id");
        let id_b = new_instance_id().expect("random instance id");
        assert!(!id_a.is_empty());
        assert_ne!(id_a, id_b);

        let hello = ClientHello {
            protocol: PROTOCOL_VERSION,
            client_version: "0.13.0".into(),
        };
        let answer = answer_hello(&hello, "0.13.0", &id_a).expect("matching protocol");
        assert_eq!(answer.protocol, PROTOCOL_VERSION);
        assert_eq!(answer.app_version, "0.13.0");
        assert_eq!(answer.instance, id_a);
    }

    #[test]
    fn cli_r12_without_a_random_id_the_pipe_stays_closed() {
        assert_eq!(require_instance_id(|| None), None);
        assert_eq!(require_instance_id(|| Some(String::new())), None);
        assert_eq!(
            require_instance_id(|| Some("inst-ok".to_owned())).as_deref(),
            Some("inst-ok")
        );
    }
}
