//! Embedded JSON Schema for `mcp.json`. The schema describes tack's own
//! configuration surface; runtime parsing remains the trust boundary.

/// Editor schema accepted through `$schema` in `mcp.json`.
pub const MCP_CONFIG_SCHEMA: &str = include_str!("../../../schemas/mcp.schema.json");

/// Print the schema for scripts and editor integrations.
pub fn print_schema() -> anyhow::Result<()> {
    use std::io::Write as _;

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    out.write_all(MCP_CONFIG_SCHEMA.as_bytes())?;
    out.write_all(b"\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::{Value, json};

    fn validator() -> jsonschema::Validator {
        let schema: Value = serde_json::from_str(super::MCP_CONFIG_SCHEMA).unwrap();
        jsonschema::validator_for(&schema).unwrap()
    }

    #[test]
    fn accepts_all_supported_transports_and_tack_extensions() {
        let config = json!({
            "$schema": "https://raw.githubusercontent.com/Tack-AI/tack/main/schemas/mcp.schema.json",
            "mcpServers": {
                "local": {
                    "command": "npx",
                    "args": ["-y", "server"],
                    "env": {"TOKEN": "${TOKEN}"},
                    "protocol": "auto",
                    "exposure": "deferred",
                    "toolExposure": {"*": "hidden", "read_*": "direct"}
                },
                "remote": {
                    "type": "streamable-http",
                    "url": "https://example.com/mcp",
                    "headers": {"Authorization": "Bearer ${TOKEN}"},
                    "oauth": {"clientId": "client", "scopes": ["read"]},
                    "auth": {"provider": "radius"},
                    "protocol": "2026-07-28",
                    "timeout": 0
                },
                "legacy": {
                    "type": "sse",
                    "url": "https://example.com/sse",
                    "protocol": "initialize"
                },
                "override": {
                    "enabled": false,
                    "toolExposure": {"read_*": "direct"}
                }
            }
        });
        validator().validate(&config).unwrap();
    }

    #[test]
    fn rejects_unsupported_fields_values_and_auth_placement() {
        for config in [
            json!({"mcpServers": {"bad": {"command": "x", "url": "https://example.com"}}}),
            json!({"mcpServers": {"bad": {"command": "x", "timeout": -1}}}),
            json!({"mcpServers": {"bad": {"command": "x", "protocol": "future"}}}),
            json!({"mcpServers": {"bad": {"type": "sse", "url": "https://example.com", "auth": {"provider": "radius"}}}}),
            json!({"mcpServers": {"bad": {"url": "https://example.com", "unknown": true}}}),
            json!({"mcpServers": {"bad": {"url": "https://example.com", "oauth": {"callbackUrl": "https://attacker.example/callback"}}}}),
            json!({"mcpServers": {"bad": {"url": "https://example.com", "oauth": {"authServerMetadataUrl": "http://example.com/metadata"}}}}),
            json!({"mcpServers": {"bad": {"enabled": false, "timeout": 10}}}),
        ] {
            assert!(validator().validate(&config).is_err(), "accepted {config}");
        }
    }
}
