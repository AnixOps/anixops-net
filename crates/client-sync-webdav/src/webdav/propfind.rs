//! Reading the `207 Multi-Status` answer of a `PROPFIND` with `Depth: 1`. The answer is hostile input: only the
//! last part of each `href` is taken, and only as a plain name below the listed directory. No address from the
//! answer is ever requested. Document type definitions are refused, and entities are not expanded.

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::storage::{is_identifier, DEVICE_SUFFIX};
use crate::{Entry, StorageError};

#[derive(Default)]
struct Current {
    href: String,
    is_dir: bool,
}

#[derive(Default)]
struct Parser<'a> {
    /// The name of the listed directory.
    directory: &'a str,
    depth: usize,
    seen_root: bool,
    current: Option<Current>,
    in_href: bool,
    entries: Vec<Entry>,
}

/// The entry an `href` names: `.../<directory>/<name>`. The directory itself and anything else is `None`.
fn child(href: &str, directory: &str) -> Option<String> {
    let path = href.trim().trim_end_matches('/');
    let mut parts = path.rsplit('/');
    let (name, parent) = (parts.next()?, parts.next()?);
    let plain =
        is_identifier(name.strip_suffix(DEVICE_SUFFIX).unwrap_or(name)) || name == "vault.json";
    (parent == directory && plain).then(|| name.to_string())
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
            "href" => self.in_href = true,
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
            "response" => {
                let Some(current) = self.current.take() else {
                    return Ok(());
                };
                if let Some(name) = child(&current.href, self.directory) {
                    if self.entries.len() >= max {
                        return Err(StorageError::TooManyEntries);
                    }
                    self.entries.push(Entry {
                        name,
                        is_dir: current.is_dir,
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, text: &str) {
        if let Some(current) = self.current.as_mut().filter(|_| self.in_href) {
            current.href.push_str(text);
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
    if !parser.seen_root || parser.depth != 0 {
        return Err(StorageError::BadResponse);
    }
    Ok(parser.entries)
}
