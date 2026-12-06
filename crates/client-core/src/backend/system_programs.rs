//! The Windows programs the core starts (PowerShell for the name resolution rules of the mesh), by their absolute
//! paths in the system directory as Windows itself reports it (`GetSystemDirectoryW`). A bare `powershell.exe` is
//! looked up in the program's own folder first, and `%SystemRoot%` comes from the environment: either would let a
//! program someone put in place run with the service's rights (LocalSystem).

use std::ffi::OsString;
use std::io::Read;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

/// Keeps the programs from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";

/// The system directory (`C:\Windows\System32`), from Windows rather than from the environment.
fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = vec![0u16; 260];
    loop {
        let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer holds `capacity` UTF-16 units; the call writes at most that many.
        let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), capacity) } as usize;
        if length == 0 {
            return Err(format!(
                "the system directory could not be read: {}",
                std::io::Error::last_os_error()
            ));
        }
        if length < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buffer[..length])));
        }
        // Too small: `length` is the size needed, terminator included.
        buffer.resize(length, 0);
    }
}

fn program(relative: &str) -> Result<Command, String> {
    let mut command = Command::new(system_directory()?.join(relative));
    command.creation_flags(CREATE_NO_WINDOW);
    Ok(command)
}

/// A command that runs `script` in Windows PowerShell with no profile, no prompts and no window. Values go to the
/// script through the environment, never through its text.
pub fn powershell(script: &str) -> Result<Command, String> {
    let mut command = program(POWERSHELL)?;
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]);
    Ok(command)
}

/// How often [`run`] looks whether the program has ended.
const POLL: Duration = Duration::from_millis(25);

/// Runs `command` to its end, or kills it after `timeout` and answers an error. The output is collected on threads of
/// their own, so that a program that fills a pipe cannot stall the wait, and nothing is read from a program that
/// was killed but for what it had written. PowerShell can hang for long where WMI/CIM does (at boot, or with a
/// broken repository): without a limit, whoever waits for it would wait for ever.
pub fn run(mut command: Command, timeout: Duration) -> Result<Output, String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("the program could not start: {error}"))?;
    fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<Vec<u8>> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    }
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!(
                    "the program did not end within {} s and was stopped",
                    timeout.as_secs()
                ));
            }
            Ok(None) => thread::sleep(POLL),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("the program could not be waited for: {error}"));
            }
        }
    };
    // A killed program's children may keep a pipe open: give the readers a moment, not for ever.
    let collect = |handle: thread::JoinHandle<Vec<u8>>| {
        let until = Instant::now() + Duration::from_secs(2);
        while !handle.is_finished() && Instant::now() < until {
            thread::sleep(POLL);
        }
        if handle.is_finished() {
            handle.join().unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let (stdout, stderr) = (collect(stdout), collect(stderr));
    status.map(|status| Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_programs_are_started_from_the_system_directory() {
        let directory = system_directory().expect("the system directory");
        assert!(directory.is_absolute(), "{}", directory.display());
        assert!(
            directory
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("System32")),
            "{}",
            directory.display()
        );
        let path = directory.join(POWERSHELL);
        assert!(path.is_file(), "{} exists", path.display());
        assert_eq!(
            powershell("'ok'").unwrap().get_program(),
            directory.join(POWERSHELL).as_os_str()
        );
    }

    #[test]
    fn a_program_that_hangs_is_killed_at_the_limit() {
        let started = Instant::now();
        let error = run(
            powershell("Start-Sleep -Seconds 120").unwrap(),
            Duration::from_secs(2),
        )
        .expect_err("the limit stops it");
        assert!(error.contains("did not end"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(30));
        let output = run(powershell("'ok'").unwrap(), Duration::from_secs(60)).unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ok");
    }
}
