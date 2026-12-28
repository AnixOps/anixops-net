//! Reading the `207 Multi-Status` answer of a `PROPFIND` with `Depth: 1`. The answer is hostile input: only the
//! last part of each `href` is taken, and only as a plain name below the listed directory. No address from the
//! answer is ever requested. Document type definitions are refused, and entities are not expanded. An answer
//! without the listed directory itself, or with an error for it, is not a listing.

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::storage::{is_identifier, DEVICE_SUFFIX};
use crate::{Entry, StorageError};

#[derive(Default)]
struct Current {
    href: Option<String>,
    /// The status of the whole entry, not of one property.
    status: String,
    is_dir: bool,
}

#[derive(Default)]
struct Parser<'a> {
    /// The name of the listed directory.
    directory: &'a str,
    depth: usize,
    seen_root: bool,
    seen_directory: bool,
    in_status: bool,
    current: Option<Current>,
    in_href: bool,
    entries: Vec<Entry>,
}

/// What an `href` names.
enum Named {
    Directory,
    Child(String),
    Other,
}

/// `.../<directory>/<name>` or, relative to the listed directory, `<name>`; the directory itself is
/// `.../<directory>` or `.`.
fn named(href: &str, directory: &str) -> Named {
    let href = href.trim();
    if href == "." || href == "./" {
        return Named::Directory;
    }
    let path = href.strip_prefix("./").unwrap_or(href);
    let mut parts = path.trim_end_matches('/').rsplit('/');
    let name = parts.next().unwrap_or_default();
    let plain = is_identifier(name.strip_suffix(DEVICE_SUFFIX).unwrap_or(name));
    match parts.next() {
        Some(parent) if parent == directory && plain => Named::Child(name.to_string()),
        None if plain && name != directory => Named::Child(name.to_string()),
        _ if name == directory => Named::Directory,
        _ => Named::Other,
    }
}

/// Whether a status line is a success.
fn success(status: &str) -> bool {
    let code = status.split_whitespace().nth(1);
    code.is_some_and(|code| code.starts_with('2'))
}

impl Parser<'_> {
    fn start(&mut self, name: &str) -> Result<(), StorageError> {
        if self.depth == 0 {
            if self.seen_root || name != "multistatus" {
                return Err(StorageError::BadResponse);
            }
            self.seen_root = true;
        }
        self.depth += 1;
        match name {
            "response" => self.current = Some(Current::default()),
            "href" => {
                self.in_href = true;
                if let Some(current) = &mut self.current {
                    current.href.get_or_insert_with(String::new);
                }
            }
            // Directly in a response; those of properties are a level deeper.
            "status" if self.depth == 3 => self.in_status = true,
            "collection" => self.collection(),
            _ => {}
        }
        Ok(())
    }

    fn collection(&mut self) {
        if let Some(current) = &mut self.current {
            current.is_dir = true;
        }
    }

    fn end(&mut self, name: &str, max: usize) -> Result<(), StorageError> {
        self.depth = self.depth.checked_sub(1).ok_or(StorageError::BadResponse)?;
        match name {
            "href" => self.in_href = false,
            "status" => self.in_status = false,
            "response" => self.response(max)?,
            _ => {}
        }
        Ok(())
    }

    fn response(&mut self, max: usize) -> Result<(), StorageError> {
        let Some(current) = self.current.take() else {
            return Ok(());
        };
        let Some(href) = &current.href else {
            return Ok(());
        };
        match named(href, self.directory) {
            Named::Directory => {
                if !current.status.is_empty() && !success(&current.status) {
                    return Err(StorageError::BadResponse);
                }
                self.seen_directory = true;
            }
            Named::Child(name) => {
                if self.entries.len() >= max {
                    return Err(StorageError::TooManyEntries);
                }
                self.entries.push(Entry {
                    name,
                    is_dir: current.is_dir,
                });
            }
            Named::Other => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str) {
        let Some(current) = &mut self.current else {
            return;
        };
        if let Some(href) = current.href.as_mut().filter(|_| self.in_href) {
            href.push_str(text);
        } else if self.in_status {
            current.status.push_str(text);
        }
    }
}

pub(super) fn entries(
    body: &[u8],
    directory: &str,
    max: usize,
) -> Result<Vec<Entry>, StorageError> {
    let body = std::str::from_utf8(body).map_err(|_| StorageError::BadResponse)?;
    let mut reader = Reader::from_str(body);
    let mut parser = Parser {
        directory,
        ..Parser::default()
    };
    loop {
        let event = reader.read_event().map_err(|_| StorageError::BadResponse)?;
        match event {
            Event::Start(tag) => parser.start(tag.local_name().as_ref())?,
            Event::Empty(tag) => {
                let name = tag.local_name();
                parser.start(name.as_ref())?;
                parser.end(name.as_ref(), max)?;
            }
            Event::End(tag) => parser.end(tag.local_name().as_ref(), max)?,
            Event::Text(text) => parser.text(&text),
            Event::CData(text) => parser.text(&text),
            // Not expanded; a name with one in it is not a plain name.
            Event::GeneralRef(_) => parser.text("&"),
            Event::DocType(_) => return Err(StorageError::BadResponse),
            Event::Eof => break,
            _ => {}
        }
    }
    // A cut-off answer must not look like a short listing.
    if !parser.seen_root || parser.depth != 0 || !parser.seen_directory {
        return Err(StorageError::BadResponse);
    }
    Ok(parser.entries)
}
