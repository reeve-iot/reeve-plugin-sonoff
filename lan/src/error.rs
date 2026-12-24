use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    KeyMissing,
    KeyWrong,
    NotEncrypted,
    Unreadable,
    UnsupportedType(String),
    UnknownDevice,
    AddressUnknown,
    StateUnknown,
    StateOnlyOverMulticast,
    ChannelUnknown(u8),
    NotDimmable,
    Unreachable(String),
    NoAnswer(u16),
    Refused(i64),
    GivenUp,
    NoThread(String),
}

impl Error {
    pub(crate) fn needs_the_operator(&self) -> bool {
        matches!(self, Error::KeyMissing | Error::KeyWrong | Error::NotEncrypted | Error::Refused(401 | 404))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::KeyMissing => write!(f, "the device encrypts its messages and no device key is configured"),
            Error::KeyWrong => write!(f, "the device key does not open the messages of the device"),
            Error::NotEncrypted => write!(
                f,
                "the device does not encrypt its messages although a device key is configured; remove the key if it runs in DIY mode"
            ),
            Error::Unreadable => write!(f, "the device sent a message that is not valid JSON"),
            Error::UnsupportedType(kind) => write!(f, "devices of the type '{}' are not supported", kind.escape_debug()),
            Error::UnknownDevice => write!(f, "the device is not known"),
            Error::AddressUnknown => write!(f, "the device has not announced itself on the network and no address is configured"),
            Error::StateUnknown => write!(f, "the device has not reported its state yet"),
            Error::StateOnlyOverMulticast => write!(
                f,
                "the device answers at its address, but its firmware reports its state only over multicast, and no announcement arrives here"
            ),
            Error::ChannelUnknown(outlet) => write!(f, "the device has no channel {}", outlet + 1),
            Error::NotDimmable => write!(f, "the device cannot be dimmed"),
            Error::Unreachable(reason) => write!(f, "the device cannot be reached: {reason}"),
            Error::NoAnswer(status) => write!(f, "the device answered with HTTP status {status} and no result"),
            Error::Refused(400) => write!(f, "the device could not read the request (error 400); check the device key"),
            Error::Refused(401) => write!(f, "the device accepts only encrypted requests (error 401); configure its device key"),
            Error::Refused(404) => {
                write!(f, "another device answers at this address (error 404); check the identifier and the address")
            }
            Error::Refused(422) => write!(f, "the device does not support this setting (error 422)"),
            Error::NoThread(reason) => write!(f, "no thread can be started to watch it: {reason}"),
            Error::GivenUp => write!(f, "the command was given up before its turn came"),
            Error::Refused(code) => write!(f, "the device refused the request with error {code}"),
        }
    }
}

impl std::error::Error for Error {}
