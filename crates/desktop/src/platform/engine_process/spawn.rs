//! Starting a program.

use super::{EngineError, Output, Running, job, job::Job};
use std::{
    ffi::OsString,
    fmt,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED,
};

/// SAI-R8: `Debug` shows neither the arguments nor the environment.
#[derive(Clone, PartialEq, Eq)]
pub struct EngineSpec {
    /// An absolute path inside `inside`.
    pub program: PathBuf,
    /// The folder of the parts, or the place where the program was found.
    pub inside: PathBuf,
    pub args: Vec<OsString>,
    /// Added to the environment of the app.
    pub env: Vec<(OsString, OsString)>,
}

impl fmt::Debug for EngineSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineSpec")
            .field("args_len", &self.args.len())
            .field("env_len", &self.env.len())
            .finish_non_exhaustive()
    }
}

#[allow(clippy::disallowed_methods, reason = "SAI entry point")]
fn engine_command(program: &Path) -> Command {
    std::process::Command::new(program)
}

fn resolved_program(program: &Path, folder: &Path) -> Option<PathBuf> {
    if !program.is_absolute() {
        return None;
    }
    // Links and `..` are followed before the comparison.
    let program = program.canonicalize().ok()?;
    let folder = folder.canonicalize().ok()?;
    (folder.is_dir() && program.is_file() && program.starts_with(folder)).then_some(program)
}

/// Starts a program that runs until it is ended. Needs a runtime.
pub fn start(spec: &EngineSpec) -> Result<Running, EngineError> {
    let program = resolved_program(&spec.program, &spec.inside).ok_or(EngineError::Refused)?;
    let folder = program.parent().ok_or(EngineError::Refused)?;
    let mut command = engine_command(&program);
    command
        .args(&spec.args)
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Suspended, so that it is in its job before it can start anything.
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS | CREATE_SUSPENDED);
    let mut child = command.spawn().map_err(|_| EngineError::Launch)?;
    let held = Job::holding(&child).and_then(|held| {
        job::resume(child.id())?;
        Ok(held)
    });
    match held {
        Ok(held) => Ok(Running::new(child, held)),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(EngineError::Launch)
        }
    }
}

/// Runs a program to its end, at most `limit`. Dropping the future ends it.
pub async fn run(spec: &EngineSpec, limit: Duration) -> Result<Output, EngineError> {
    start(spec)?.finish(limit).await
}
