//! Exit codes, following sysexits(3) where one fits. The same table as the macOS tool (docs/macos-cli.md).

use crate::wire::ErrorCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Ok,
    /// The core tried and failed (the tunnel did not come up, an import was refused).
    Failure,
    /// `status --quiet`: the core answered, but the tunnel is not connected (like `systemctl is-active`).
    NotConnected,
    /// EX_USAGE: wrong arguments, or a request not valid in the current state.
    Usage,
    /// EX_DATAERR: no such group or node, or import text with no usable node.
    DataError,
    /// EX_NOINPUT: the import file cannot be read.
    NoInput,
    /// EX_UNAVAILABLE: the core is not running, or cannot do it now.
    Unavailable,
    /// EX_SOFTWARE: an internal error of the tool.
    Software,
    /// EX_OSERR: a system call failed.
    OsError,
    /// EX_TEMPFAIL: the core did not answer in time.
    Timeout,
    /// EX_PROTOCOL: the tool and the core speak different protocol versions, or the answer was garbled.
    Protocol,
}

impl Exit {
    pub const fn code(self) -> u8 {
        match self {
            Self::Ok => 0,
            Self::Failure => 1,
            Self::NotConnected => 3,
            Self::Usage => 64,
            Self::DataError => 65,
            Self::NoInput => 66,
            Self::Unavailable => 69,
            Self::Software => 70,
            Self::OsError => 71,
            Self::Timeout => 75,
            Self::Protocol => 76,
        }
    }
}

impl From<ErrorCode> for Exit {
    fn from(error: ErrorCode) -> Self {
        match error {
            ErrorCode::Usage => Self::Usage,
            ErrorCode::NotFound | ErrorCode::InvalidData => Self::DataError,
            ErrorCode::Failed => Self::Failure,
            ErrorCode::Timeout => Self::Timeout,
            ErrorCode::Unavailable => Self::Unavailable,
            ErrorCode::UnsupportedVersion => Self::Protocol,
        }
    }
}

/// Why no answer came from the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Nothing listens on the core's socket or pipe: the service or daemon is not running.
    NotRunning,
    Timeout,
    /// The core did not greet the tool as it should (an older core that does not know the command-line role
    /// closes the channel), or its answer was not a response.
    Protocol,
    /// A system call failed; the text is the system's.
    System(String),
    /// The core greeted the tool and then refused it, saying why (this user may not control the core).
    Refused(String),
}

impl From<&TransportError> for Exit {
    fn from(error: &TransportError) -> Self {
        match error {
            TransportError::NotRunning | TransportError::Refused(_) => Self::Unavailable,
            TransportError::Timeout => Self::Timeout,
            TransportError::Protocol => Self::Protocol,
            TransportError::System(_) => Self::OsError,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_are_the_documented_ones() {
        let table = [
            (Exit::Ok, 0),
            (Exit::Failure, 1),
            (Exit::NotConnected, 3),
            (Exit::Usage, 64),
            (Exit::DataError, 65),
            (Exit::NoInput, 66),
            (Exit::Unavailable, 69),
            (Exit::Software, 70),
            (Exit::OsError, 71),
            (Exit::Timeout, 75),
            (Exit::Protocol, 76),
        ];
        for (exit, code) in table {
            assert_eq!(exit.code(), code);
        }
    }

    #[test]
    fn a_core_error_maps_as_on_the_mac() {
        let table = [
            (ErrorCode::Usage, 64),
            (ErrorCode::NotFound, 65),
            (ErrorCode::InvalidData, 65),
            (ErrorCode::Failed, 1),
            (ErrorCode::Timeout, 75),
            (ErrorCode::Unavailable, 69),
            (ErrorCode::UnsupportedVersion, 76),
        ];
        for (error, code) in table {
            assert_eq!(Exit::from(error).code(), code, "{error:?}");
        }
    }

    #[test]
    fn a_core_that_is_not_running_is_69() {
        assert_eq!(Exit::from(&TransportError::NotRunning).code(), 69);
        assert_eq!(Exit::from(&TransportError::Timeout).code(), 75);
        assert_eq!(Exit::from(&TransportError::Protocol).code(), 76);
        assert_eq!(Exit::from(&TransportError::System("x".into())).code(), 71);
        assert_eq!(Exit::from(&TransportError::Refused("x".into())).code(), 69);
    }
}
