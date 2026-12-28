use crate::error::{Error, Result};
use crate::platform::{Process, SpawnMode};
use crate::util::CommandLine;
use std::process::Command;
use tokio::io::AsyncReadExt;

pub struct SystemCommand {
    command: Command,
}

impl SystemCommand {
    pub fn new(command: Command) -> Self {
        Self { command }
    }

    pub async fn run(self, process: &dyn Process) -> Result<Vec<u8>> {
        let program = self.command.get_program().to_string_lossy().into_owned();
        let command = self.command.get_command();
        let mut child = process.spawn(self.command, SpawnMode::Attached)?;
        let mut stdout = child.take_stdout();
        let mut stderr = child.take_stderr();
        let (mut out, mut err) = (Vec::new(), Vec::new());

        let read_out = stdout.read_to_end(&mut out);
        let read_err = stderr.read_to_end(&mut err);
        let (_, _, success) = tokio::join!(read_out, read_err, child.wait());

        if success {
            return Ok(out);
        }
        let stderr = String::from_utf8_lossy(&err).into_owned();
        Err(Error::SystemCommandFailed(program, command, stderr))
    }
}
