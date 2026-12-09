use std::fmt;
use std::io;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Io,
    InvalidArchive,
    InvalidDeflate,
    Unsupported,
    LimitExceeded,
    InvalidEntry,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    InvalidArchive(&'static str),
    InvalidDeflate(DeflateErrorKind),
    InvalidEntryDeflate(DeflateErrorKind),
    Unsupported(&'static str),
    LimitExceeded(&'static str),
    InvalidEntry(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeflateErrorKind {
    UnexpectedEof,
    ReservedBlockType,
    OversubscribedCodeLengthTree,
    IncompleteCodeLengthTree,
    OversubscribedLiteralLengthTree,
    IncompleteLiteralLengthTree,
    OversubscribedDistanceTree,
    IncompleteDistanceTree,
    RepeatWithoutPreviousCodeLength,
    CodeLengthRepeatOverrun,
    EndOfBlockCodeMissing,
    ReservedLiteralLengthSymbol,
    ReservedDistanceSymbol,
    DistanceBeforeOutputStart,
    StoredLengthComplementMismatch,
    InvalidHuffmanCode,
    MissingDistanceTree,
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Error::Io(_) => ErrorKind::Io,
            Error::InvalidArchive(_) => ErrorKind::InvalidArchive,
            Error::InvalidDeflate(_) => ErrorKind::InvalidDeflate,
            Error::InvalidEntryDeflate(_) => ErrorKind::InvalidEntry,
            Error::Unsupported(_) => ErrorKind::Unsupported,
            Error::LimitExceeded(_) => ErrorKind::LimitExceeded,
            Error::InvalidEntry(_) => ErrorKind::InvalidEntry,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => write!(f, "I/O error: {}", error),
            Error::InvalidArchive(reason) => write!(f, "invalid ZIP archive: {}", reason),
            Error::InvalidDeflate(reason) => write!(f, "invalid DEFLATE stream: {:?}", reason),
            Error::InvalidEntryDeflate(reason) => {
                write!(f, "invalid ZIP entry DEFLATE stream: {:?}", reason)
            }
            Error::Unsupported(reason) => write!(f, "unsupported ZIP feature: {}", reason),
            Error::LimitExceeded(limit) => write!(f, "ZIP limit exceeded: {}", limit),
            Error::InvalidEntry(reason) => write!(f, "invalid ZIP entry: {}", reason),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}
