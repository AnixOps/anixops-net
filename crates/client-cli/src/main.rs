//! `anixops`: see the library.

use std::process::ExitCode;

#[cfg(any(target_os = "linux", windows))]
fn main() -> ExitCode {
    use client_cli::channel::{IpcCore, DEFAULT_ENDPOINT};
    use client_cli::exit::Exit;
    use client_cli::run::{run, Core, Environment};
    use client_cli::text::{detect, system_locale, Words};

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words = Words(detect(|name| std::env::var(name).ok(), system_locale));
    let connect = |socket: Option<&str>| -> Box<dyn Core> {
        Box::new(IpcCore::new(socket.unwrap_or(DEFAULT_ENDPOINT), VERSION))
    };
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok();
    let stdin = std::io::stdin();
    let mut stdin = stdin.lock();
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr().lock();
    let mut environment = Environment {
        words,
        version: VERSION,
        connect: &connect,
        stdin: &mut stdin,
        stdout: &mut stdout,
        stderr: &mut stderr,
        home,
    };
    let exit: Exit = run(&arguments, &mut environment);
    ExitCode::from(exit.code())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() -> ExitCode {
    eprintln!("anixops: not available on this system (the macOS tool ships inside the app)");
    ExitCode::from(69)
}
