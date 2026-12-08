//! Rust port of the `HotkeyProtocol` wire contract.

#![forbid(unsafe_code)]

pub const VERSION: u8 = 2;
pub const BROKER_EXE_NAME: &str = "Segra.Hotkeys.exe";
pub const MAX_BINDINGS: i32 = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum BrokerMessage {
    SetBindings = 1,
    BindingsAck = 2,
    Fired = 3,
    Shutdown = 4,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyBinding {
    pub id: i32,
    pub keys: Vec<i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProtocolError {
    EndOfStream,
    InvalidBindingCount(i32),
}

impl ProtocolError {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::EndOfStream => "System.IO.EndOfStreamException",
            Self::InvalidBindingCount(_) => "System.IO.InvalidDataException",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::EndOfStream => "Unable to read beyond the end of the stream.".into(),
            Self::InvalidBindingCount(count) => {
                format!("Binding count {count} is out of range.")
            }
        }
    }
}

pub struct ProtocolReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> ProtocolReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn read_byte(&mut self) -> Result<u8, ProtocolError> {
        let byte = *self
            .bytes
            .get(self.position)
            .ok_or(ProtocolError::EndOfStream)?;
        self.position += 1;
        Ok(byte)
    }

    fn read_i32(&mut self) -> Result<i32, ProtocolError> {
        let mut bytes = [0; 4];
        for byte in &mut bytes {
            *byte = self.read_byte()?;
        }
        Ok(i32::from_le_bytes(bytes))
    }
}

/// Matches C# interpolation in `PipeNameForSession` for the session id's decimal text.
pub fn pipe_name_for_session(session_id: i64) -> Result<String, String> {
    Ok(format!("Segra_Hotkeys_{session_id}"))
}

/// `BinaryWriter` wire layout: discriminator, i32 binding count, then id/key-count/keys.
pub fn write_bindings(bindings: &[KeyBinding]) -> Vec<u8> {
    let mut bytes = vec![BrokerMessage::SetBindings as u8];
    bytes.extend_from_slice(&(bindings.len() as i32).to_le_bytes());
    for binding in bindings {
        let key_count = binding.keys.len().min(u8::MAX as usize);
        bytes.extend_from_slice(&binding.id.to_le_bytes());
        bytes.push(key_count as u8);
        for key in binding.keys.iter().take(key_count) {
            bytes.extend_from_slice(&key.to_le_bytes());
        }
    }
    bytes
}

/// Reads the binding count payload after the caller has consumed the message discriminator.
pub fn read_bindings(reader: &mut ProtocolReader<'_>) -> Result<Vec<KeyBinding>, ProtocolError> {
    let count = reader.read_i32()?;
    if !(0..=MAX_BINDINGS).contains(&count) {
        return Err(ProtocolError::InvalidBindingCount(count));
    }
    let mut bindings = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let id = reader.read_i32()?;
        let key_count = reader.read_byte()?;
        let mut keys = Vec::with_capacity(key_count as usize);
        for _ in 0..key_count {
            keys.push(reader.read_i32()?);
        }
        bindings.push(KeyBinding { id, keys });
    }
    Ok(bindings)
}

/// Unknown enum bytes are preserved, as C# casts any byte to `BrokerMessage`.
pub fn write_message(message: u8) -> Vec<u8> {
    vec![message]
}

pub fn read_message(reader: &mut ProtocolReader<'_>) -> Result<u8, ProtocolError> {
    reader.read_byte()
}

pub fn write_fired(id: i32) -> Vec<u8> {
    let mut bytes = vec![BrokerMessage::Fired as u8];
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn reference() -> Value {
        serde_json::from_str(include_str!("../reference/reference-results.json"))
            .expect("C# reference output is valid JSON")
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02X}")).collect()
    }

    #[test]
    fn constants_and_pipe_name_match_csharp() {
        let expected = reference();
        assert_eq!(VERSION, expected["version"].as_u64().unwrap() as u8);
        assert_eq!(BROKER_EXE_NAME, expected["brokerExeName"].as_str().unwrap());
        assert_eq!(
            MAX_BINDINGS,
            expected["maxBindings"].as_i64().unwrap() as i32
        );
        assert_eq!(
            pipe_name_for_session(42),
            Ok(expected["pipeName"].as_str().unwrap().into())
        );
    }

    #[test]
    fn bindings_use_the_csharp_little_endian_layout() {
        let expected = reference();
        let bindings = vec![
            KeyBinding {
                id: 0x0102_0304,
                keys: vec![0x1122_3344, -2],
            },
            KeyBinding {
                id: -7,
                keys: vec![0x5566_7788],
            },
        ];
        let wire = write_bindings(&bindings);
        assert_eq!(hex(&wire), expected["writeBindingsHex"].as_str().unwrap());
        let mut reader = ProtocolReader::new(&wire[1..]);
        assert_eq!(read_bindings(&mut reader).unwrap(), bindings);

        let keys = (0..260).collect::<Vec<i32>>();
        let clamped = write_bindings(&[KeyBinding { id: 9, keys }]);
        assert_eq!(
            clamped.len(),
            expected["clampedLength"].as_u64().unwrap() as usize
        );
        assert_eq!(
            hex(&clamped[..18]),
            expected["clampedPrefixHex"].as_str().unwrap()
        );
        assert_eq!(
            clamped[9],
            expected["clampedKeyCount"].as_u64().unwrap() as u8
        );
        assert_eq!(
            hex(&clamped[clamped.len() - 4..]),
            expected["clampedLastKeyHex"].as_str().unwrap()
        );

        let too_many = (0..65)
            .map(|id| KeyBinding { id, keys: vec![] })
            .collect::<Vec<_>>();
        let too_many_wire = write_bindings(&too_many);
        assert_eq!(
            hex(&too_many_wire),
            expected["tooManyBindingsHex"].as_str().unwrap()
        );
    }

    #[test]
    fn message_and_fired_frames_match_csharp() {
        let expected = reference();
        assert_eq!(
            hex(&write_message(BrokerMessage::BindingsAck as u8)),
            expected["bindingsAckHex"].as_str().unwrap()
        );
        assert_eq!(
            hex(&write_message(254)),
            expected["unknownMessageHex"].as_str().unwrap()
        );
        assert_eq!(
            hex(&write_fired(-123_456_789)),
            expected["firedHex"].as_str().unwrap()
        );
        let mut reader = ProtocolReader::new(&[254, 99]);
        assert_eq!(
            read_message(&mut reader),
            Ok(expected["readUnknownMessage"].as_u64().unwrap() as u8)
        );
    }

    #[test]
    fn count_and_truncation_errors_match_csharp() {
        let expected = reference();
        for (bytes, key) in [
            (&[255, 255, 255, 255][..], "badCount"),
            (&[65, 0, 0, 0][..], "excessiveCount"),
            (&[1, 0][..], "truncatedCount"),
            (&[1, 0, 0, 0, 1, 0, 0, 0, 1][..], "truncatedKey"),
        ] {
            let error = read_bindings(&mut ProtocolReader::new(bytes)).unwrap_err();
            assert_eq!(error.type_name(), expected[key]["type"].as_str().unwrap());
            assert_eq!(error.message(), expected[key]["message"].as_str().unwrap());
        }
        assert_eq!(
            read_message(&mut ProtocolReader::new(&[]))
                .unwrap_err()
                .message(),
            expected["readMessageEof"]["message"].as_str().unwrap()
        );
    }
}
