//! The messages between the engine and its clients: the window, the command
//! line, and tools of other people. Messages follow JSON-RPC 2.0, one per line.

mod events;
mod requests;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

pub use events::*;
pub use probe::{Halt, Interface};
pub use requests::*;
pub use symbols::{Cell, Child, Format, Location, Static, Value as Variable};

/// Both sides must have the same version, because messages change.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+60");

/// Includes the terminating newline and leaves room for hex-encoded memory.
pub const MAX_REQUEST_BYTES: usize = 4 * 1024 * 1024;

/// A question to the engine. Its type says what the answer looks like.
pub trait Request: Serialize + DeserializeOwned {
    const METHOD: &'static str;
    type Reply: Serialize + DeserializeOwned;
}

/// One line, in either direction.
#[derive(Debug, Serialize, Deserialize)]
pub struct Message {
    pub jsonrpc: Version,
    /// Missing in events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub enum Version {
    #[default]
    #[serde(rename = "2.0")]
    V2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    pub const UNKNOWN_METHOD: i32 = -32601;
    pub const WRONG_PARAMETERS: i32 = -32602;
    /// The request was understood but did not succeed.
    pub const FAILED: i32 = 1;

    /// The chip lets no debugger in before it is erased.
    pub const LOCKED: i32 = 2;

    /// The program is in Stop or Standby, where its memory does not answer. The
    /// same request works when it is awake or halted.
    pub const ASLEEP: i32 = 3;

    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: Self::FAILED,
            message: message.into(),
        }
    }
}

/// Encode a large result once off the debug thread, even with multiple clients.
pub struct PreparedResult(String);

impl PreparedResult {
    pub fn new(value: &impl Serialize) -> Self {
        Self(serde_json::to_string(value).expect("responses are valid JSON"))
    }

    pub fn line(&self, id: u64) -> String {
        format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{}}}\n",
            self.0
        )
    }
}

impl Message {
    fn empty() -> Self {
        Self {
            jsonrpc: Version::V2,
            id: None,
            method: None,
            params: None,
            result: None,
            error: None,
        }
    }

    pub fn request<R: Request>(id: u64, request: &R) -> Self {
        let params = serde_json::to_value(request).expect("requests are valid JSON");
        Self {
            id: Some(id),
            method: Some(R::METHOD.into()),
            // Requests without content have no parameters.
            params: (!params.is_null()).then_some(params),
            ..Self::empty()
        }
    }

    pub fn response(id: u64, result: Result<Value, Failure>) -> Self {
        let (result, error) = match result {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            id: Some(id),
            result,
            error,
            ..Self::empty()
        }
    }

    /// Asks the engine to close this connection.
    pub fn goodbye() -> Self {
        Self {
            method: Some("goodbye".into()),
            ..Self::empty()
        }
    }

    pub fn is_goodbye(&self) -> bool {
        self.id.is_none() && self.method.as_deref() == Some("goodbye")
    }

    pub fn event(event: &Event) -> Self {
        let Value::Object(mut fields) = serde_json::to_value(event).expect("events are valid JSON")
        else {
            unreachable!("events are written as objects");
        };
        Self {
            method: match fields.remove("event") {
                Some(Value::String(name)) => Some(name),
                _ => None,
            },
            params: fields.remove("data"),
            ..Self::empty()
        }
    }

    /// `None` if it is not an event, or one from a newer version.
    pub fn into_event(self) -> Option<Event> {
        // Move large sample arrays into the tagged event instead of serializing them again.
        let mut fields = serde_json::Map::new();
        fields.insert("event".into(), Value::String(self.method?));
        fields.insert("data".into(), self.params.unwrap_or_default());
        serde_json::from_value(Value::Object(fields)).ok()
    }

    pub fn to_line(&self) -> String {
        let mut line = serde_json::to_string(self).expect("messages are valid JSON");
        line.push('\n');
        line
    }
}

/// Bytes are sent as hexadecimal text, which people can read too.
pub mod hex {
    use serde::{Deserialize as _, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode(&text).ok_or_else(|| D::Error::custom("bytes must be hexadecimal, like 0a1b"))
    }

    pub fn encode(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let digit = |value: u8| char::from(DIGITS[usize::from(value)]);
        let digits = bytes.iter().flat_map(|b| [digit(b >> 4), digit(b & 15)]);
        digits.collect()
    }

    /// Allows spaces between bytes.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let digits: Option<Vec<u8>> = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_digit(16).map(|digit| digit as u8))
            .collect();
        let digits = digits?;
        let (pairs, rest) = digits.as_chunks::<2>();
        rest.is_empty()
            .then(|| pairs.iter().map(|[high, low]| high << 4 | low).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_follow_json_rpc() {
        let line = Message::request(
            7,
            &Step {
                kind: StepKind::Over,
            },
        )
        .to_line();
        assert_eq!(
            line,
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"step\",\"params\":{\"kind\":\"over\"}}\n"
        );
        let message: Message = serde_json::from_str(&line).unwrap();
        let call = Call::parse(&message.method.unwrap(), message.params).unwrap();
        assert!(matches!(
            call,
            Call::Step(Step {
                kind: StepKind::Over
            })
        ));
        assert_eq!(
            Message::request(1, &Pause {}).to_line(),
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"halt\",\"params\":{}}\n"
        );
    }

    #[test]
    fn explains_wrong_requests() {
        let unknown = Call::parse("fly", None).unwrap_err();
        assert_eq!(unknown.code, Failure::UNKNOWN_METHOD);
        let wrong = Call::parse("step", None).unwrap_err();
        assert_eq!(wrong.code, Failure::WRONG_PARAMETERS);
        // Requests without content may leave the parameters out.
        assert!(Call::parse("halt", None).is_ok());
    }

    #[test]
    fn events_survive_both_ways() {
        let event = Event::Log(Log {
            channel: 0,
            text: "ready\n".into(),
        });
        let line = Message::event(&event).to_line();
        assert_eq!(
            line,
            "{\"jsonrpc\":\"2.0\",\"method\":\"log\",\"params\":{\"channel\":0,\"text\":\"ready\\n\"}}\n"
        );
        let message: Message = serde_json::from_str(&line).unwrap();
        assert_eq!(message.into_event(), Some(event));
    }

    #[test]
    fn bytes_are_readable() {
        assert_eq!(hex::encode(&[0, 0xAB]), "00ab");
        assert_eq!(hex::decode("00 AB"), Some(vec![0, 0xAB]));
        assert_eq!(hex::decode("0"), None);
        assert_eq!(hex::decode("zz"), None);
    }
}
