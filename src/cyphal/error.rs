use std::fmt;

/// Error of the transport layer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CyphalError {
    InvalidPayloadLength,
    InvalidFrameLength,
    InvalidNodeId,
    InvalidSubjectId,
    InvalidServiceId,
    /// Neither service transfers nor multi-frame messages can be anonymous.
    AnonymousTransferNotAllowed,
    /// CRC mismatch of a multi-frame transfer. Some frames were lost or corrupted.
    CrcMismatch,
}

impl fmt::Display for CyphalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPayloadLength => "invalid payload length",
            Self::InvalidFrameLength => "invalid frame length",
            Self::InvalidNodeId => "invalid node ID",
            Self::InvalidSubjectId => "invalid subject ID",
            Self::InvalidServiceId => "invalid service ID",
            Self::AnonymousTransferNotAllowed => "this transfer cannot be anonymous",
            Self::CrcMismatch => "CRC mismatch of a multi-frame transfer",
        })
    }
}

impl std::error::Error for CyphalError {}
