//! The commands of `anixops-mcp` about paired phones (docs/mcp-mobile.md): `pair`, `phones`, `remove`, and
//! the backend `--phone` serves.

use std::io::{self, BufRead, IsTerminal, Write};
use std::net::{IpAddr, TcpListener};
use std::process::ExitCode;
use std::time::Duration;

use client_mcp::link::{LinkBackend, Pairing};
use client_mcp::phones::{self, Phones};
use qrcode::render::unicode::Dense1x2;
use qrcode::QrCode;

/// How long `pair` waits for the phone.
const PATIENCE: Duration = Duration::from_secs(5 * 60);

fn open() -> io::Result<Phones> {
    let dir = phones::default_dir().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "cannot find the user's configuration folder",
        )
    })?;
    Phones::open(dir)
}

fn finish(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("anixops-mcp: {error}");
            ExitCode::from(74)
        }
    }
}

/// The paired phone called `name`, as the MCP server's backend.
pub fn backend(name: &str) -> Result<LinkBackend, ExitCode> {
    let found = open().and_then(|mut phones| {
        let phone = phones.get(name);
        Ok(match phone {
            Some(phone) => Some((phones.identity()?, phone)),
            None => None,
        })
    });
    match found {
        Ok(Some((identity, phone))) => {
            Ok(LinkBackend::new(identity, env!("CARGO_PKG_VERSION"), phone))
        }
        Ok(None) => {
            eprintln!("anixops-mcp: no paired phone is called {name}; see anixops-mcp phones");
            Err(ExitCode::from(66))
        }
        Err(error) => Err(finish(Err(error))),
    }
}

/// `anixops-mcp phones`.
pub fn list() -> ExitCode {
    finish(open().map(|phones| {
        let paired = phones.list();
        if paired.is_empty() {
            println!("No phone is paired. Pair one with: anixops-mcp pair");
        }
        for phone in paired {
            let addresses: Vec<String> = phone.addresses.iter().map(ToString::to_string).collect();
            println!("{}\t{}", phone.name, addresses.join(", "));
        }
    }))
}

/// `anixops-mcp remove NAME`.
pub fn remove(name: &str) -> ExitCode {
    finish(open().and_then(|mut phones| {
        if phones.remove(name)? {
            println!("Removed {name}. Remove this computer in AnixOps Net on the phone too.");
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no paired phone is called {name}"),
            ))
        }
    }))
}

/// `anixops-mcp pair [--address IP]... [--name NAME]`.
pub fn pair(args: &[String]) -> Result<ExitCode, String> {
    let mut given: Vec<IpAddr> = Vec::new();
    let mut name = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--address" => {
                let address = rest.next().ok_or("--address needs an IP address")?;
                given.push(
                    address
                        .parse()
                        .map_err(|_| format!("{address} is not an IP address"))?,
                );
            }
            "--name" => name = Some(rest.next().ok_or("--name needs a name")?.clone()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(finish(wait_for_phone(
        &given,
        &name.unwrap_or_else(computer_name),
    )))
}

/// The computer's name, as the phone lists it.
fn computer_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|variable| std::env::var(variable).ok())
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "computer".to_string())
}

fn wait_for_phone(given: &[IpAddr], name: &str) -> io::Result<()> {
    let mut phones = open()?;
    let identity = phones.identity()?;
    let addresses = phones::local_addresses(given)?;
    if addresses.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "this computer has no local network address; pass one with --address",
        ));
    }
    let listener = TcpListener::bind(phones::pairing_bind(&addresses))?;
    let pairing = Pairing::new(listener, identity, addresses)?;
    let code = pairing.code().to_string();
    println!("Scan this code with AnixOps Net on the phone (same network or mesh):\n");
    println!("{}", terminal_code(&code)?);
    println!("\n{code}\n\nWaiting up to 5 minutes. Press Ctrl+C to stop.");
    let phone = pairing.wait(name, PATIENCE)?;
    let from = phone.addresses.first().map(|address| address.ip());
    print!("{}", save_prompt(&phone.name, from));
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        println!("Not saved. Remove this computer on the phone too.");
        return Ok(());
    }
    let saved = phones.add(&phone)?;
    println!("Saved. Start the MCP server for it with: anixops-mcp --phone \"{saved}\"");
    Ok(())
}

/// The question before a phone is saved: its name as it would be saved, and where it called from.
fn save_prompt(name: &str, from: Option<IpAddr>) -> String {
    let shown = phones::shown_name(name);
    let from = from.map_or_else(String::new, |address| format!(" from {address}"));
    format!("A phone named \"{shown}\" answered{from}. Save it? [y/N] ")
}

/// The code as a QR code of block characters. On a Unix terminal it is drawn black on white whatever the
/// terminal's colours; elsewhere it is drawn for a dark background.
fn terminal_code(code: &str) -> io::Result<String> {
    let code = QrCode::new(code.as_bytes()).map_err(io::Error::other)?;
    let coloured = cfg!(unix) && io::stdout().is_terminal();
    let (dark, light) = if coloured {
        (Dense1x2::Dark, Dense1x2::Light)
    } else {
        (Dense1x2::Light, Dense1x2::Dark)
    };
    let drawn = code
        .render::<Dense1x2>()
        .dark_color(dark)
        .light_color(light)
        .build();
    Ok(if coloured {
        drawn
            .lines()
            .map(|line| format!("\u{1b}[30;107m{line}\u{1b}[0m"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        drawn
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_where_the_phone_called_from() {
        let from = "192.168.1.20".parse().ok();
        assert_eq!(
            save_prompt("a\"$(x)", from),
            "A phone named \"a___x_\" answered from 192.168.1.20. Save it? [y/N] "
        );
    }
}
