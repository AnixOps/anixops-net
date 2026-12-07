//! Runs one command line against a core: the part of the tool that is not the channel, so that a test can
//! stand in for the core and for the terminal.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::Value;

use crate::args::{self, Action, ImportSource, Invocation, Request, UsageError};
use crate::exit::{Exit, TransportError};
use crate::output;
use crate::text::Words;
use crate::wire::{ControlResponse, MAX_IMPORT_BYTES};

/// The core as the tool sees it: one request, one answer.
pub trait Core {
    fn call(
        &self,
        call: &str,
        args: Value,
        patience: Duration,
    ) -> Result<ControlResponse, TransportError>;
}

/// What the tool runs in: its words, its version, its terminal, and how to reach the core (`socket` is the
/// `--socket` option).
pub struct Environment<'a> {
    pub words: Words,
    pub version: &'a str,
    pub connect: &'a dyn Fn(Option<&str>) -> Box<dyn Core>,
    pub stdin: &'a mut dyn Read,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
    /// The user's home folder, for `~` in a file name.
    pub home: Option<String>,
}

pub fn run(arguments: &[String], environment: &mut Environment) -> Exit {
    let words = environment.words;
    let invocation = match args::parse(arguments) {
        Ok(invocation) => invocation,
        Err(error) => {
            let _ = writeln!(
                environment.stderr,
                "anixops: {}",
                usage_message(&error, words)
            );
            let _ = writeln!(environment.stderr, "{}", words.t("cli.hint.help"));
            return Exit::Usage;
        }
    };
    let request = match &invocation.action {
        Action::Help => {
            let _ = writeln!(environment.stdout, "{}", output::usage(words));
            return Exit::Ok;
        }
        Action::Version => {
            let _ = writeln!(environment.stdout, "anixops {}", environment.version);
            return Exit::Ok;
        }
        Action::Request(request) => request.clone(),
        Action::Import(source) => match read_import(source, environment) {
            Ok(text) => Request::Import { text },
            Err(exit) => return exit,
        },
    };
    exchange(&invocation, &request, environment)
}

fn exchange(invocation: &Invocation, request: &Request, environment: &mut Environment) -> Exit {
    let words = environment.words;
    let core = (environment.connect)(invocation.socket.as_deref());
    let response = match core.call(
        request.call(),
        request.args(),
        invocation.effective_timeout(),
    ) {
        Ok(response) => response,
        Err(error) => {
            if !invocation.quiet {
                let _ = writeln!(
                    environment.stderr,
                    "anixops: {}",
                    transport_message(&error, words)
                );
            }
            return Exit::from(&error);
        }
    };
    if invocation.json {
        let _ = writeln!(environment.stdout, "{}", output::json(&response));
    } else if !invocation.quiet {
        let text = output::render(&response, request, words);
        if !text.is_empty() {
            if response.ok {
                let _ = writeln!(environment.stdout, "{text}");
            } else {
                let _ = writeln!(environment.stderr, "{text}");
            }
        }
    }
    output::exit_of(&response, request, invocation.quiet)
}

fn read_import(source: &ImportSource, environment: &mut Environment) -> Result<String, Exit> {
    let words = environment.words;
    let data = match source {
        ImportSource::Text(text) => return Ok(text.clone()),
        ImportSource::File(path) => {
            let path = expand_home(path, environment.home.as_deref());
            match std::fs::read(&path) {
                Ok(data) => data,
                Err(_) => {
                    let _ = writeln!(
                        environment.stderr,
                        "anixops: {}",
                        words.f("cli.err.file", &[&path])
                    );
                    return Err(Exit::NoInput);
                }
            }
        }
        ImportSource::StandardInput => {
            let mut data = Vec::new();
            // One byte more than allowed is enough to know it is too much.
            let limit = MAX_IMPORT_BYTES as u64 + 1;
            if environment
                .stdin
                .take(limit)
                .read_to_end(&mut data)
                .is_err()
            {
                let _ = writeln!(
                    environment.stderr,
                    "anixops: {}",
                    words.f("cli.err.file", &["-"])
                );
                return Err(Exit::NoInput);
            }
            data
        }
    };
    match String::from_utf8(data) {
        Ok(text) if text.len() < MAX_IMPORT_BYTES => Ok(text),
        _ => {
            let _ = writeln!(
                environment.stderr,
                "anixops: {}",
                words.t("cli.err.import_size")
            );
            Err(Exit::DataError)
        }
    }
}

fn expand_home(path: &str, home: Option<&str>) -> String {
    match (path.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.trim_end_matches(['/', '\\'])),
        _ => path.to_string(),
    }
}

pub fn usage_message(error: &UsageError, words: Words) -> String {
    match error {
        UsageError::NeedsValue(flag) => words.f("cli.usage.error.needs_value", &[flag]),
        UsageError::TimeoutRange => words.t("cli.usage.error.timeout").to_string(),
        UsageError::UnknownOption(option) => words.f("cli.usage.error.unknown_option", &[option]),
        UsageError::MissingCommand => words.t("cli.usage.error.missing_command").to_string(),
        UsageError::UnknownCommand(name) => words.f("cli.usage.error.unknown_command", &[name]),
        UsageError::NoArguments(name, extra) => {
            words.f("cli.usage.error.no_arguments", &[name, extra])
        }
        UsageError::NoGroup(name) => words.f("cli.usage.error.no_group", &[name]),
        UsageError::VersionArguments => words.t("cli.usage.error.version").to_string(),
        UsageError::ModeUsage => words.t("cli.usage.error.mode").to_string(),
        UsageError::ModeValue => words.t("cli.usage.error.mode_value").to_string(),
        UsageError::SelectUsage => words.t("cli.usage.error.select").to_string(),
        UsageError::ImportUsage => words.t("cli.usage.error.import").to_string(),
    }
}

pub fn transport_message(error: &TransportError, words: Words) -> String {
    match error {
        TransportError::NotRunning => words.t("cli.err.not_running").to_string(),
        TransportError::Timeout => words.t("cli.err.timeout").to_string(),
        TransportError::Protocol => words.t("cli.err.protocol").to_string(),
        TransportError::System(text) => words.f("cli.err.system", &[text]),
        TransportError::Refused(text) => text.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{self, ControlStatus, ErrorCode};
    use client_strings::Language;
    use std::cell::RefCell;
    use std::io::Cursor;
    use std::rc::Rc;

    type Asked = Vec<(String, Value, Duration)>;

    /// A core that answers from a script and remembers what it was asked.
    struct Scripted {
        answer: Result<ControlResponse, TransportError>,
        asked: Rc<RefCell<Asked>>,
    }

    impl Core for Scripted {
        fn call(
            &self,
            call: &str,
            args: Value,
            patience: Duration,
        ) -> Result<ControlResponse, TransportError> {
            self.asked
                .borrow_mut()
                .push((call.to_string(), args, patience));
            self.answer.clone()
        }
    }

    struct Run {
        exit: Exit,
        out: String,
        err: String,
        asked: Asked,
    }

    fn run_with(
        arguments: &[&str],
        answer: Result<ControlResponse, TransportError>,
        stdin: &str,
    ) -> Run {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let shared = Rc::clone(&asked);
        let connect = move |_: Option<&str>| -> Box<dyn Core> {
            Box::new(Scripted {
                answer: answer.clone(),
                asked: Rc::clone(&shared),
            })
        };
        let mut input = Cursor::new(stdin.as_bytes().to_vec());
        let mut out = Vec::new();
        let mut err = Vec::new();
        let exit = {
            let mut environment = Environment {
                words: Words(Language::English),
                version: "1.2.0",
                connect: &connect,
                stdin: &mut input,
                stdout: &mut out,
                stderr: &mut err,
                home: Some("/home/me".into()),
            };
            let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
            run(&arguments, &mut environment)
        };
        let asked = asked.borrow().clone();
        Run {
            exit,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            asked,
        }
    }

    fn status_answer(connection: &str) -> Result<ControlResponse, TransportError> {
        Ok(ControlResponse {
            ok: true,
            status: Some(ControlStatus {
                connection: connection.into(),
                node: None,
                group: None,
                mode: "rule".into(),
                connected_since: None,
                app_version: "1.2.0".into(),
            }),
            ..ControlResponse::default()
        })
    }

    #[test]
    fn version_and_help_need_no_core() {
        let version = run_with(&["version"], Err(TransportError::NotRunning), "");
        assert_eq!(version.exit, Exit::Ok);
        assert_eq!(version.out, "anixops 1.2.0\n");
        assert!(version.asked.is_empty());
        let help = run_with(&["--help"], Err(TransportError::NotRunning), "");
        assert_eq!(help.exit, Exit::Ok);
        assert!(help.out.contains("anixops <command>") || help.out.contains("Usage"));
        assert!(help.asked.is_empty());
    }

    #[test]
    fn a_usage_mistake_is_64_and_asks_nothing() {
        let run = run_with(&["frobnicate"], Err(TransportError::NotRunning), "");
        assert_eq!(run.exit.code(), 64);
        assert!(run.err.contains("frobnicate"), "{}", run.err);
        assert!(run.out.is_empty());
        assert!(run.asked.is_empty());
    }

    #[test]
    fn a_core_that_is_not_running_is_69_and_says_so() {
        let run = run_with(&["status"], Err(TransportError::NotRunning), "");
        assert_eq!(run.exit.code(), 69);
        assert!(run.err.contains("not running"), "{}", run.err);
        // Quiet says nothing, the code still tells.
        let quiet = run_with(&["status", "-q"], Err(TransportError::NotRunning), "");
        assert_eq!(quiet.exit.code(), 69);
        assert!(quiet.err.is_empty());
    }

    #[test]
    fn each_transport_failure_has_its_code() {
        for (error, code) in [
            (TransportError::Timeout, 75),
            (TransportError::Protocol, 76),
            (TransportError::System("denied".into()), 71),
        ] {
            let run = run_with(&["nodes"], Err(error), "");
            assert_eq!(run.exit.code(), code);
        }
    }

    #[test]
    fn status_quiet_is_3_while_not_connected() {
        let idle = run_with(&["status", "-q"], status_answer("disconnected"), "");
        assert_eq!(idle.exit.code(), 3);
        assert!(idle.out.is_empty() && idle.err.is_empty());
        let up = run_with(&["status", "-q"], status_answer("connected"), "");
        assert_eq!(up.exit.code(), 0);
        let plain = run_with(&["status"], status_answer("disconnected"), "");
        assert_eq!(plain.exit.code(), 0);
        assert!(plain.out.starts_with("State: Disconnected (disconnected)"));
        assert_eq!(plain.asked[0].0, wire::STATUS);
        assert_eq!(plain.asked[0].2, Duration::from_secs(10));
    }

    #[test]
    fn json_prints_the_answer_even_for_a_refusal() {
        let refusal = Ok(ControlResponse::failure(
            ErrorCode::NotFound,
            "No node is named \"x\".",
        ));
        let run = run_with(&["select", "x", "--json"], refusal, "");
        assert_eq!(run.exit.code(), 65);
        let value: Value = serde_json::from_str(&run.out).unwrap();
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"], "notFound");
        assert!(run.err.is_empty());
    }

    #[test]
    fn a_refusal_goes_to_stderr_with_its_code() {
        let refusal = Ok(ControlResponse::failure(
            ErrorCode::Failed,
            "the tunnel did not come up",
        ));
        let run = run_with(&["connect"], refusal, "");
        assert_eq!(run.exit.code(), 1);
        assert_eq!(run.err, "Error: the tunnel did not come up\n");
        assert_eq!(run.asked[0].2, Duration::from_secs(45));
    }

    #[test]
    fn import_reads_standard_input_and_a_link_as_given() {
        let ok = Ok(ControlResponse::done("imported", "Imported", None));
        let piped = run_with(&["import", "-"], ok.clone(), "vless://abc\n");
        assert_eq!(piped.exit, Exit::Ok);
        assert_eq!(piped.asked[0].0, wire::IMPORT);
        assert_eq!(piped.asked[0].1["text"], "vless://abc\n");
        assert_eq!(piped.asked[0].2, Duration::from_secs(90));
        let link = run_with(&["import", "https://example.com/sub?token=t"], ok, "");
        assert_eq!(link.asked[0].1["text"], "https://example.com/sub?token=t");
        // The link is never printed back.
        assert!(!link.out.contains("token") && !link.err.contains("token"));
    }

    #[test]
    fn import_of_a_missing_file_is_66() {
        let ok = Ok(ControlResponse::done("imported", "Imported", None));
        let missing = run_with(&["import", "/nonexistent/anixops-nodes.txt"], ok, "");
        assert_eq!(missing.exit.code(), 66);
        assert!(missing.asked.is_empty());
    }

    #[test]
    fn import_that_is_too_large_is_refused_before_it_is_sent() {
        let ok = Ok(ControlResponse::done("imported", "Imported", None));
        let big = "a".repeat(MAX_IMPORT_BYTES);
        let run = run_with(&["import", "-"], ok, &big);
        assert_eq!(run.exit.code(), 65);
        assert!(run.asked.is_empty());
    }

    #[test]
    fn a_home_folder_is_expanded_in_a_file_name() {
        assert_eq!(
            expand_home("~/nodes.txt", Some("/home/me/")),
            "/home/me/nodes.txt"
        );
        assert_eq!(expand_home("nodes.txt", Some("/home/me")), "nodes.txt");
        assert_eq!(expand_home("~/x", None), "~/x");
    }
}
