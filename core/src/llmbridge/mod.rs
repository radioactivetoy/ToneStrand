//! The LLM bridge: what an LLM may ask of ToneStrand through MCP, and the rules that keep the pedal and the
//! person's presets safe. No drawing and no I/O here except the audit log; the app hosts the channel and the
//! review UI (`src/window/llm/`) and `tonestrand --mcp` (`src/cli/mcp.rs`) speaks MCP on stdio.
//!
//! Safety rests on four things (see `docs/LLM_BRIDGE.md`):
//! - a closed list of tools (`protocol`): no raw pedal access, no files, no credentials;
//! - every change is checked against the effects list and the unit before it is applied (`engine`);
//! - a raise of a level-like knob past a cap, and a save to a slot, always need the person's click (`limits`);
//! - every call is written to an audit log (`audit`).

pub mod audit;
pub mod channel;
pub mod checkup;
pub mod connect;
pub mod engine;
pub mod knowledge;
pub mod levels;
pub mod limits;
pub mod protocol;
pub mod settings;

/// How the person lets the LLM work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    /// The LLM can read the effects list and presets, and make drafts in new tabs; it never touches the pedal.
    #[default]
    Drafts,
    /// Changes to the loaded preset are applied to the pedal's edit buffer as they come (never saved to a slot).
    Live,
}
