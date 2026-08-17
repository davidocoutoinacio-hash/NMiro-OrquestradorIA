use std::collections::HashMap;
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    Hello {
        protocol_version: u16,
        token: String,
    },
    HelloAck {
        protocol_version: u16,
    },
    Request {
        request_id: String,
        command: Command,
    },
    Response {
        request_id: String,
        ok: bool,
        payload: Option<serde_json::Value>,
        error: Option<DaemonErrorPayload>,
    },
    Event {
        event: DaemonEvent,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Command {
    Ping,
    ListSessions,
    Spawn {
        terminal_id: String,
        #[serde(default)]
        node_id: String,
        #[serde(default)]
        flow_id: String,
        #[serde(default = "default_provider_id")]
        provider_id: String,
        program: String,
        args: Vec<String>,
        cwd: String,
        rows: u16,
        cols: u16,
        #[serde(default)]
        env: HashMap<String, String>,
    },
    Attach {
        terminal_id: String,
        after_sequence: u64,
    },
    /// Consulta única (sem assinatura): devolve os eventos de output já
    /// bufferizados no ring da sessão após `after_sequence`, sem registrar um
    /// assinante. Usado para repintar um xterm.js recém-criado (ex.: card
    /// remontado) sem duplicar o encaminhamento de eventos ao vivo, que
    /// continua deduplicado por terminal em `DaemonServiceRuntime::attach`.
    Replay {
        terminal_id: String,
        after_sequence: u64,
    },
    Write {
        terminal_id: String,
        data_base64: String,
    },
    Resize {
        terminal_id: String,
        rows: u16,
        cols: u16,
    },
    Kill {
        terminal_id: String,
    },
    DismissOrphan {
        terminal_id: String,
    },
    Shutdown {
        kill_agents: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum DaemonEvent {
    Output {
        terminal_id: String,
        sequence: u64,
        data_base64: String,
    },
    Exited {
        terminal_id: String,
        exit_code: u32,
        signal: Option<String>,
    },
    SessionChanged {
        session: SessionMetadata,
    },
    SecurityAlert {
        terminal_id: Option<String>,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionMetadata {
    pub terminal_id: String,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub flow_id: String,
    #[serde(default = "default_provider_id")]
    pub provider_id: String,
    pub pid: Option<u32>,
    pub process_started_at: u64,
    pub program: String,
    pub cwd: String,
    pub rows: u16,
    pub cols: u16,
    pub last_sequence: u64,
    pub transcript_path: String,
    pub state: SessionState,
}

fn default_provider_id() -> String {
    "custom".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Running,
    Exited,
    Orphaned,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DaemonErrorPayload {
    pub code: String,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("frame has {actual} bytes; maximum is {maximum}")]
    FrameTooLarge { actual: usize, maximum: usize },
    #[error("invalid JSON frame: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

pub fn write_frame(writer: &mut impl Write, frame: &Frame) -> Result<(), ProtocolError> {
    let payload = serde_json::to_vec(frame)?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            actual: payload.len(),
            maximum: MAX_FRAME_BYTES,
        });
    }
    writer.write_all(&(payload.len() as u32).to_be_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

pub fn read_frame(reader: &mut impl Read) -> Result<Frame, ProtocolError> {
    let mut header = [0_u8; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            actual: length,
            maximum: MAX_FRAME_BYTES,
        });
    }
    let mut payload = vec![0_u8; length];
    reader.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trip_preserves_a_command() {
        let frame = Frame::Request {
            request_id: "req-1".into(),
            command: Command::Resize {
                terminal_id: "terminal-1".into(),
                rows: 42,
                cols: 120,
            },
        };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &frame).unwrap();
        assert_eq!(read_frame(&mut bytes.as_slice()).unwrap(), frame);
    }

    #[test]
    fn rejects_declared_oversize_before_allocating_payload() {
        let bytes = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes();
        let error = read_frame(&mut bytes.as_slice()).unwrap_err();
        assert!(matches!(error, ProtocolError::FrameTooLarge { .. }));
    }

    #[test]
    fn rejects_truncated_frames() {
        let mut bytes = Vec::from(20_u32.to_be_bytes());
        bytes.extend_from_slice(b"short");
        let error = read_frame(&mut bytes.as_slice()).unwrap_err();
        assert!(matches!(error, ProtocolError::Io(_)));
    }

    #[test]
    fn rejects_an_oversize_outbound_frame() {
        let frame = Frame::Hello {
            protocol_version: PROTOCOL_VERSION,
            token: "x".repeat(MAX_FRAME_BYTES),
        };
        let error = write_frame(&mut Vec::new(), &frame).unwrap_err();
        assert!(matches!(error, ProtocolError::FrameTooLarge { .. }));
    }
}
