//! The way to the app: finds its pipe, or starts the app and waits for it.

mod launch;
mod pipe;
mod system;

use crate::limits::CONNECT_RETRY;
use mypikpak_core::retry::next_delay_ms;
use mypikpak_domain::{
    control::{
        AppFrame, AppHello, ClientFrame, ClientHello, ControlError, ControlErrorCode,
        ControlOutcome, ControlRequest, PROTOCOL_VERSION,
    },
    limits,
};

use pipe::{Pipe, PipeError};

pub(crate) use pipe::Deadline;
pub(crate) use system::System;
#[cfg(test)]
pub(crate) use system::user_sid;

/// The pipe to talk to and the user it has to belong to.
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) owner: String,
}

/// What the client asks of this computer; tests stand in for it.
pub(crate) trait Host {
    /// CLI-R2.
    fn switched_on(&self) -> bool;
    /// `None`: the user cannot be named.
    fn target(&self) -> Option<Target>;
    /// CLI-R3: not from an elevated program and not in session 0.
    fn may_start(&self) -> bool;
    fn start_app(&self) -> bool;
    fn pause(&self, delay_ms: u64);
    /// CLI-R12: the same for every try of this run, different for every run.
    fn request_id(&self) -> String;
}

/// Why a conversation ended without a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Broken {
    Lost,
    TimedOut,
    Garbled,
}

impl From<PipeError> for Broken {
    fn from(error: PipeError) -> Self {
        match error {
            PipeError::TimedOut => Self::TimedOut,
            PipeError::Garbled => Self::Garbled,
            _ => Self::Lost,
        }
    }
}

/// A connection after both hellos.
pub(crate) struct Session {
    pipe: Pipe,
    pub(crate) hello: AppHello,
}

impl Session {
    pub(crate) fn send(
        &mut self,
        request: &ControlRequest,
        deadline: &Deadline,
    ) -> Result<(), Broken> {
        send(
            &mut self.pipe,
            &ClientFrame::Request(request.clone()),
            deadline,
        )
    }

    pub(crate) fn next(&mut self, deadline: &Deadline) -> Result<AppFrame, Broken> {
        let frame = self.pipe.read_frame(deadline)?;
        serde_json::from_slice(&frame).map_err(|_| Broken::Garbled)
    }
}

fn send(pipe: &mut Pipe, frame: &ClientFrame, deadline: &Deadline) -> Result<(), Broken> {
    let body = serde_json::to_vec(frame).map_err(|_| Broken::Garbled)?;
    Ok(pipe.write_frame(&body, deadline)?)
}

/// The request fits into one frame.
pub(crate) fn check_size(request: &ControlRequest) -> Result<(), ControlError> {
    let fits = serde_json::to_vec(&ClientFrame::Request(request.clone()))
        .is_ok_and(|body| body.len() <= limits::CONTROL_FRAME_MAX_BYTES);
    if fits {
        return Ok(());
    }
    Err(ControlError::new(
        ControlErrorCode::Usage,
        "The command is too long.",
        "Split it into several commands.",
    ))
}

fn unreachable_app(message: &str, hint: &str) -> ControlError {
    ControlError::new(ControlErrorCode::AppUnreachable, message, hint)
}

fn garbled() -> ControlError {
    ControlError::new(
        ControlErrorCode::VersionMismatch,
        "The app sent something this program does not understand.",
        "Use the mypikpak.exe beside the running app.",
    )
}

/// The answer to the hello of the client. Only the two hello frames keep their
/// form in every version, so the number is read before anything else.
// reuse-ignore: client parses the app hello frame; desktop answer_hello builds the server reply
fn read_hello(frame: &[u8]) -> Result<AppHello, ControlError> {
    let value: serde_json::Value = serde_json::from_slice(frame).map_err(|_| garbled())?;
    let theirs = value["body"]["protocol"].as_u64();
    match serde_json::from_value::<AppFrame>(value.clone()) {
        Ok(AppFrame::Hello(hello)) if hello.protocol == PROTOCOL_VERSION => Ok(hello),
        // The app refuses before the hello, for example when it is busy.
        Ok(AppFrame::Reply(reply)) => match reply.outcome {
            ControlOutcome::Error(error) => Err(error),
            ControlOutcome::Data(_) => Err(garbled()),
        },
        _ if value["frame"] == "hello" && theirs != Some(u64::from(PROTOCOL_VERSION)) => {
            Err(ControlError::new(
                ControlErrorCode::VersionMismatch,
                format!("The app speaks another protocol than this program ({PROTOCOL_VERSION})."),
                "Update MyPikPak and use the mypikpak.exe beside it.",
            ))
        }
        _ => Err(garbled()),
    }
}

/// Opens the pipe and exchanges the hellos. With `launch`, a missing app is
/// started, and started once more if it goes away before its hello.
// reuse-ignore: opens the control pipe and performs its handshake
pub(crate) fn connect(
    host: &dyn Host,
    launch: bool,
    deadline: &Deadline,
) -> Result<Session, ControlError> {
    let target = host.target().ok_or_else(|| {
        unreachable_app(
            "The user of this terminal is unknown.",
            "Try another terminal.",
        )
    })?;
    let (mut started, mut lost_once) = (false, false);
    let mut delays = (0..).map_while(|attempt| next_delay_ms(&CONNECT_RETRY, attempt, None));
    loop {
        if deadline.passed() {
            return Err(unreachable_app(
                "No answer within the time.",
                "Use a longer --timeout.",
            ));
        }
        let mut busy = false;
        match Pipe::open(&target.name, &target.owner) {
            Ok(mut pipe) => {
                let hello = ClientFrame::Hello(ClientHello {
                    protocol: PROTOCOL_VERSION,
                    client_version: env!("CARGO_PKG_VERSION").to_owned(),
                });
                let answer =
                    send(&mut pipe, &hello, deadline).and_then(|()| Ok(pipe.read_frame(deadline)?));
                match answer {
                    Ok(frame) => {
                        let hello = read_hello(&frame)?;
                        return Ok(Session { pipe, hello });
                    }
                    Err(Broken::Lost) if launch && !lost_once => {
                        // CLI-R5: it was just ending.
                        (started, lost_once) = (false, true);
                    }
                    Err(Broken::Garbled) => return Err(garbled()),
                    Err(_) => {
                        return Err(unreachable_app(
                            "MyPikPak did not answer.",
                            "Look whether MyPikPak still runs.",
                        ));
                    }
                }
            }
            Err(PipeError::Foreign) => {
                return Err(unreachable_app(
                    "The pipe belongs to another user; nothing was sent.",
                    "Close the program that holds it.",
                ));
            }
            Err(PipeError::Busy) => busy = true,
            Err(_) if !launch => {
                return Err(unreachable_app(
                    "MyPikPak is not running.",
                    "Open MyPikPak, or leave --no-launch away.",
                ));
            }
            Err(_) if !started => {
                if !host.may_start() {
                    return Err(unreachable_app(
                        "MyPikPak is not running and is not started from an elevated terminal or a service.",
                        "Open MyPikPak yourself.",
                    ));
                }
                if !host.start_app() {
                    return Err(unreachable_app(
                        "MyPikPak could not be started.",
                        "mypikpak-desktop.exe has to stand beside mypikpak.exe.",
                    ));
                }
                started = true;
            }
            Err(_) => {}
        }
        let Some(delay) = delays.next() else {
            return Err(if busy {
                ControlError::new(
                    ControlErrorCode::Busy,
                    "Too many commands at once.",
                    "Try again.",
                )
            } else {
                unreachable_app(
                    "MyPikPak did not open in time.",
                    "Open MyPikPak and try again.",
                )
            });
        };
        host.pause(delay);
    }
}

/// A string for a Windows call.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r3_the_tries_last_about_the_connect_timeout() {
        let total: u64 = (0..)
            .map_while(|attempt| next_delay_ms(&CONNECT_RETRY, attempt, None))
            .sum();
        assert!(
            total.abs_diff(limits::CONTROL_CONNECT_TIMEOUT_MS) < 1_000,
            "{total}"
        );
    }
}
