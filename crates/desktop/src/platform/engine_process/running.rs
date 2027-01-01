//! A program that was started. Dropping it, or a future of it, ends the program
//! and everything it started.

use super::{EngineError, job::Job, output::Tail};
use mypikpak_core::tasks::{JoinHandle, spawn_blocking};
use std::{fmt, process::Child, time::Duration};

/// What a program left. SAI-R8: `Debug` shows lengths only.
#[derive(Clone, PartialEq, Eq)]
pub struct Output {
    /// `None` while it runs or when it was ended.
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// The beginning of a stream was dropped.
    pub cut: bool,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("code", &self.code)
            .field("stdout_len", &self.stdout.len())
            .field("stderr_len", &self.stderr.len())
            .field("cut", &self.cut)
            .finish()
    }
}

pub struct Running {
    job: Job,
    id: u32,
    stdout: Tail,
    stderr: Tail,
    exit: JoinHandle<Option<i32>>,
    drains: [JoinHandle<()>; 2],
}

impl Running {
    /// Needs a runtime: the pipes and the end are waited for on its pool.
    pub(super) fn new(mut child: Child, job: Job) -> Self {
        let (stdout, stderr) = (Tail::default(), Tail::default());
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let (out_tail, err_tail) = (stdout.clone(), stderr.clone());
        let drains = [
            spawn_blocking(move || {
                if let Some(pipe) = out {
                    out_tail.drain(pipe);
                }
            }),
            spawn_blocking(move || {
                if let Some(pipe) = err {
                    err_tail.drain(pipe);
                }
            }),
        ];
        let id = child.id();
        let exit = spawn_blocking(move || child.wait().ok().and_then(|status| status.code()));
        Self {
            job,
            id,
            stdout,
            stderr,
            exit,
            drains,
        }
    }

    /// The process id.
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn is_running(&self) -> bool {
        !self.exit.is_finished()
    }

    /// What it has printed until now, for a program that tells its port.
    pub fn output(&self) -> Output {
        collected(None, &self.stdout, &self.stderr)
    }

    /// Waits for the end, at most `limit`.
    pub async fn finish(self, limit: Duration) -> Result<Output, EngineError> {
        let Self {
            job,
            stdout,
            stderr,
            mut exit,
            drains,
            ..
        } = self;
        let ended = tokio::time::timeout(limit, &mut exit).await;
        // Ends the program after the limit, and what it left behind otherwise.
        drop(job);
        let Ok(code) = ended else {
            let _ = exit.await;
            return Err(EngineError::TimedOut);
        };
        let code = code.map_err(|_| EngineError::Lost)?;
        for drain in drains {
            let _ = drain.await;
        }
        Ok(collected(code, &stdout, &stderr))
    }

    /// Ends the program and returns when it is gone.
    pub async fn end(self) -> Output {
        let Self {
            job,
            stdout,
            stderr,
            exit,
            drains,
            ..
        } = self;
        drop(job);
        let _ = exit.await;
        for drain in drains {
            let _ = drain.await;
        }
        collected(None, &stdout, &stderr)
    }
}

fn collected(code: Option<i32>, stdout: &Tail, stderr: &Tail) -> Output {
    let (stdout, out_cut) = stdout.snapshot();
    let (stderr, err_cut) = stderr.snapshot();
    Output {
        code,
        stdout,
        stderr,
        cut: out_cut || err_cut,
    }
}
