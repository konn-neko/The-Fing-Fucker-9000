//! Wire protocol for the relay tunnel. Agents always connect outbound to the
//! relay over WebSocket, so this works behind NAT and without port forwarding.

use base64::Engine;
use lantern_core::model::AgentMeta;
use serde::{Deserialize, Serialize};

/// Frames sent by the agent to the relay.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentFrame {
    Hello {
        meta: AgentMeta,
    },
    Heartbeat {
        meta: AgentMeta,
    },
    /// Complete (buffered) response, used for small errors and older agents.
    HttpResponse {
        id: String,
        status: u16,
        headers: Vec<(String, String)>,
        /// Base64 encoded body.
        body: String,
    },
    /// Streaming response: status and headers arrive first, then chunks, then end.
    HttpResponseStart {
        id: String,
        status: u16,
        headers: Vec<(String, String)>,
    },
    HttpResponseChunk {
        id: String,
        /// Base64 encoded body chunk.
        data: String,
    },
    HttpResponseEnd {
        id: String,
    },
    WsMessage {
        id: String,
        /// Base64 encoded payload.
        data: String,
        binary: bool,
    },
    WsClosed {
        id: String,
        #[serde(default)]
        reason: Option<String>,
    },
}

/// Frames sent by the relay to the agent.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayFrame {
    HelloAck {
        agent_id: String,
        name: String,
        relay_time: i64,
    },
    HeartbeatAck {
        relay_time: i64,
    },
    HttpRequest {
        id: String,
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        /// Base64 encoded body.
        body: String,
    },
    /// Ask the agent to stop streaming a response (client went away).
    HttpCancel {
        id: String,
    },
    WsOpen {
        id: String,
        path: String,
        headers: Vec<(String, String)>,
    },
    WsMessage {
        id: String,
        /// Base64 encoded payload.
        data: String,
        binary: bool,
    },
    WsClose {
        id: String,
    },
    Disconnect {
        reason: String,
    },
}

pub fn b64_encode(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn b64_decode(data: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| format!("invalid base64 payload: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_use_stable_wire_tags() {
        let f = RelayFrame::HttpRequest {
            id: "1".into(),
            method: "GET".into(),
            path: "/api/devices".into(),
            headers: vec![],
            body: String::new(),
        };
        let text = serde_json::to_string(&f).unwrap();
        assert!(text.contains("\"type\":\"http_request\""));
        let back: RelayFrame = serde_json::from_str(&text).unwrap();
        assert!(matches!(back, RelayFrame::HttpRequest { .. }));

        let a = AgentFrame::Heartbeat {
            meta: AgentMeta::default(),
        };
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains("\"type\":\"heartbeat\""));

        let start = AgentFrame::HttpResponseStart {
            id: "1".into(),
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
        };
        let text = serde_json::to_string(&start).unwrap();
        assert!(text.contains("\"type\":\"http_response_start\""));
        let chunk = AgentFrame::HttpResponseChunk {
            id: "1".into(),
            data: b64_encode(b"hello"),
        };
        let text = serde_json::to_string(&chunk).unwrap();
        assert!(text.contains("\"type\":\"http_response_chunk\""));
        let cancel = RelayFrame::HttpCancel { id: "1".into() };
        let text = serde_json::to_string(&cancel).unwrap();
        assert!(text.contains("\"type\":\"http_cancel\""));
    }

    #[test]
    fn base64_roundtrip() {
        let data = b"\x00\xffhello world";
        let enc = b64_encode(data);
        assert_eq!(b64_decode(&enc).unwrap(), data);
        assert!(b64_decode("not base64!!!").is_err());
    }
}
