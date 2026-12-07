//! `anixops`, the command-line tool of the Windows and Linux clients (docs/macos-cli.md, docs/desktop-cli.md).
//!
//! The commands, options, output and exit codes are the macOS tool's. The tool is an ordinary user's program:
//! it sends one request to the background core over the channel the window uses (`client-ipc`), greeted as
//! [`client_ipc::Role::Cli`], and the core answers only the requests of [`wire::CALLS`] (`Client::cli` in
//! `client-core`). It never reads a password, a token or a key, and it is not one of the windows the core asks
//! for a user's settings.
//!
//! - [`wire`]: what goes over the channel.
//! - [`args`]: the command line.
//! - [`output`]: the text and the JSON.
//! - [`exit`]: the exit codes.
//! - [`run`]: one command line against a core, with the terminal and the core replaceable for tests.
//! - [`channel`]: the real core (Windows and Linux).
//! - [`text`]: the words, from the shared catalogue.

pub mod args;
#[cfg(any(target_os = "linux", windows))]
pub mod channel;
pub mod exit;
pub mod output;
pub mod run;
pub mod text;
pub mod wire;
