//! A client of `memoryd mcp`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde_json::{Value, json};

use super::Sandbox;

pub struct Client {
    pub process: Child,
    pub stdin: ChildStdin,
    pub stdout: BufReader<ChildStdout>,
    pub last_id: u64,
    /// Sent with every request from revision 2026-07-28 on.
    pub meta: Option<Value>,
}

impl Client {
    pub fn start(sandbox: &Sandbox, arguments: &[&str]) -> Self {
        let mut process = sandbox
            .command(&[&["mcp"], arguments].concat())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            stdin: process.stdin.take().unwrap(),
            stdout: BufReader::new(process.stdout.take().unwrap()),
            process,
            last_id: 0,
            meta: None,
        }
    }

    /// A client of the current revision, which has no handshake.
    pub fn modern(sandbox: &Sandbox, arguments: &[&str]) -> Self {
        Self {
            meta: Some(json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1.0.0"},
                "io.modelcontextprotocol/clientCapabilities": {}
            })),
            ..Self::start(sandbox, arguments)
        }
    }

    pub fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
    }

    pub fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    pub fn send_request(&mut self, method: &str, mut params: Value) -> u64 {
        self.last_id += 1;
        if let Some(meta) = &self.meta {
            params["_meta"] = meta.clone();
        }
        self.send(&json!({
            "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params
        }));
        self.last_id
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send_request(method, params);
        let response = self.receive();
        assert_eq!(response["id"], id, "{response}");
        response
    }

    pub fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }

    /// The text and the structured content of a call that has to succeed.
    #[track_caller]
    pub fn succeed(&mut self, tool: &str, arguments: Value) -> (String, Value) {
        let response = self.call(tool, arguments);
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{response}");
        let text = result["content"][0]["text"].as_str().unwrap().to_owned();
        assert!(!text.contains('\u{1b}'));
        (text, result["structuredContent"].clone())
    }

    /// The message of a call the tool has to reject.
    #[track_caller]
    pub fn fail(&mut self, tool: &str, arguments: Value) -> String {
        let response = self.call(tool, arguments);
        let result = &response["result"];
        assert_eq!(result["isError"], true, "{response}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    pub fn tool_names(&mut self) -> Vec<String> {
        let response = self.request("tools/list", json!({}));
        response["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Closes stdin, which is how a client ends the connection.
    #[track_caller]
    pub fn close(mut self) {
        drop(self.stdin);
        assert!(self.process.wait().unwrap().success());
    }
}
