#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    io,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

pub trait BoundedCommand {
    fn bounded_output(&mut self) -> io::Result<Output>;
}

impl BoundedCommand for Command {
    fn bounded_output(&mut self) -> io::Result<Output> {
        run(self, Duration::from_secs(25))
    }
}

fn run(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW for desktop helpers
    }
    let path = std::env::temp_dir().join(format!("pv-process-{}", uuid::Uuid::new_v4()));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(path.clone());
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options.open(&path)?;
    let error_path = path.with_extension("stderr");
    let _error_cleanup = Cleanup(error_path.clone());
    let error_file = options.open(&error_path)?;
    let mut child = command
        .stdout(Stdio::from(file))
        .stderr(Stdio::from(error_file))
        .spawn()?;
    let start = Instant::now();
    loop {
        let oversized = std::fs::metadata(&path)
            .map(|m| m.len() > 128 * 1024 * 1024)
            .unwrap_or(false);
        if oversized
            || std::fs::metadata(&error_path)
                .map(|m| m.len() > 128 * 1024 * 1024)
                .unwrap_or(false)
            || start.elapsed() >= timeout
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "process exceeded time or output limit",
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                use std::io::Read;
                let mut stdout = Vec::new();
                std::fs::File::open(&path)?
                    .take(128 * 1024 * 1024 + 1)
                    .read_to_end(&mut stdout)?;
                if stdout.len() > 128 * 1024 * 1024 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "process output too large",
                    ));
                }
                let mut stderr = Vec::new();
                std::fs::File::open(&error_path)?
                    .take(64 * 1024)
                    .read_to_end(&mut stderr)?;
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn command_timeout_kills_and_reaps_child() {
        let start = Instant::now();
        let result = run(Command::new("sleep").arg("5"), Duration::from_millis(50));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn command_returns_output_and_exit_status() {
        let result = run(Command::new("printf").arg("hello"), Duration::from_secs(2)).unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"hello");
    }
}
