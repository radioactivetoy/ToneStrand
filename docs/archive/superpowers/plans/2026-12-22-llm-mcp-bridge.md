# LLM bridge (MCP) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Status:** built; the plan was extended during the build with whole edits, snapshots and footswitches, a rig profile, before/after flipping, a tone guide and sources (see docs/LLM_BRIDGE.md for what shipped).

**Goal:** Let an LLM, through MCP, create and edit presets in the running app, with live edits behind guardrails and nothing saved to a slot without the person's click.

**Architecture:** Pure rules (tool schema, limits, validation, redaction, audit) live in `core/src/llmbridge/` and are unit-tested without UI. The app hosts a local-only channel and a review UI (`src/window/llm/`); `tonestrand --mcp` is a thin stdio bridge to that channel. Every change reaches the pedal through the existing `Cmd`s and `write_slot_guarded`.

**Tech Stack:** Rust workspace (core + app), serde_json, egui. MCP over stdio as hand-written JSON-RPC unless Task 5 finds a crate worth adding.

**Spec:** `docs/archive/superpowers/specs/2026-12-22-llm-mcp-bridge-design.md`

## Global Constraints

- MCP is optional: the whole feature is off until turned on. Starting live editing needs a click. "Approve each change" is a setting (on or off); saving to a slot and raises over the cap always need a click, whatever that setting says (settled by the owner).
- Mode setting is off by default; new `Settings` fields get a value in `impl Default for Settings` (AGENTS.md rule 7).
- Pedal writes: backup first, `DevicePreset::encode_checked`, `files::write_atomic`, `SETTLE_FLASH` 750 ms, no stacked writes (AGENTS.md rule 1).
- No raw protocol tools; no tool can read `tone3000.json` or any path outside the library and drafts folders.
- Live mode changes the edit buffer only; saving to a slot always needs the person's click.
- Raise of level, master, volume, gain, mix or feedback above its cap needs approval each time (settled by the owner; never a silent clamp). Lowering is free.
- UI wording plain (rule 4); colours from `theme::` (rule 6); units via `snapshots::family_of_device` (rule 8).
- `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` stay green.

## Review Focus

- Pedal disconnects mid-session: live tools return an error and requests fall back to drafts; nothing half-sent.
- Two proposals touching the same block: the second is re-validated against the state after the first.
- LLM sends a parameter index or model that does not exist on this unit: rejected with the reason, no write.
- Preset or note text that looks like instructions: returned as data, never changes mode or approval.
- App closed or kill switch pressed with changes pending: pending proposals are dropped, live changes stay undoable.

## File Structure

- `core/src/llmbridge/mod.rs`: exports and shared types (`Tool`, `Verdict`, `Mode`).
- `core/src/llmbridge/protocol.rs`: tool schemas, request and reply types, the allowlist.
- `core/src/llmbridge/limits.rs`: which parameters are level-like, caps, step and rate limits.
- `core/src/llmbridge/validate.rs`: catalog and unit validation of a proposed change.
- `core/src/llmbridge/redact.rs` and `audit.rs`: what the LLM may see; the call log.
- `src/cli/mcp.rs`: the `--mcp` stdio bridge.
- `src/window/llm/{channel,review,live,drafts}.rs`: local channel and pairing, diff cards, live bar and undo, drafts.
- `src/window/settings.rs`: an "LLM" card.

### Task 1: Tool protocol and allowlist

**Files:** Create `core/src/llmbridge/{mod,protocol}.rs`; modify `core/src/lib.rs`.

**Interfaces:**
- Produces: `enum Tool { GetLoadedPreset, ListLibraryPresets, SearchEffects, DescribeEffect, AddBlock, ReplaceBlock, SetParam, SetBypass, CreateDraft }`, `fn parse_call(name: &str, args: &serde_json::Value) -> Result<Call, ProtocolError>`, `fn tool_schemas() -> serde_json::Value`.

- [ ] Write tests `unknown_tool_is_refused` (e.g. `op_raw`, `read_file`, `get_tone3000_token` all give `ProtocolError::NotAllowed`) and `set_param_requires_block_index_and_value`.
- [ ] Run; expect failure (module missing).
- [ ] Implement `parse_call` and `tool_schemas` in `protocol.rs`; closed enum, no fallthrough.
- [ ] Run; expect pass. Commit.

### Task 2: Limits (caps, steps, rate)

**Files:** Create `core/src/llmbridge/limits.rs`; test in the same file.

**Interfaces:**
- Consumes: catalog parameter ranges (`core/src/catalog/`).
- Produces: `fn judge(param: &ParamInfo, from: f64, to: f64, mode: Mode) -> Verdict` with `Verdict::{Apply, NeedsApproval(reason), Reject(reason)}`; `struct RateLimit` with `fn allow(&mut self, now: Instant) -> bool`.

- [ ] Tests: `lowering_level_applies_free`, `raising_level_over_cap_needs_approval`, `step_larger_than_max_is_split_or_needs_approval`, `rate_limit_blocks_burst`, `non_level_param_applies`.
- [ ] Implement; which parameters are level-like comes from a table keyed by catalog symbol, seeded from catalog ranges. Caps are placeholders until checked on a real HX Stomp; record that in the file header.
- [ ] Run; commit.

### Task 3: Validation against catalog and unit

**Files:** Create `core/src/llmbridge/validate.rs`.

**Interfaces:**
- Produces: `fn validate(change: &Change, doc: &DevicePreset, cat: &Catalog, unit: i64) -> Result<(), Vec<String>>` checking model exists, parameter exists and in range, block limit for the unit (HX Stomp: 8 blocks across both lanes), DSP estimate not over 100%.

- [ ] Tests on real fixture presets already used by `devpreset` tests: `unknown_model_rejected`, `value_out_of_range_rejected`, `ninth_block_on_stomp_rejected`, `valid_reverb_add_ok`.
- [ ] Implement using existing DSP estimate and `family_of_device`. Run; commit.

### Task 4: Redaction and audit log

**Files:** Create `core/src/llmbridge/{redact,audit}.rs`.

**Interfaces:**
- Produces: `fn redact_preset(doc: &DevicePreset, allow_notes: bool) -> serde_json::Value` (names and parameters only by default; no paths); `struct Audit` with `fn record(&mut self, call: &Call, outcome: &str)`, written with `files::write_atomic`.

- [ ] Tests: `notes_and_paths_withheld_by_default`, `audit_line_has_tool_and_outcome_not_secrets`.
- [ ] Implement; run; commit.

### Task 5: The `--mcp` stdio bridge

**Files:** Create `src/cli/mcp.rs`; modify `src/cli/mod.rs` flag list, help and dispatch.

**Interfaces:**
- Consumes: `parse_call`, `tool_schemas`. Produces: `fn mcp_tool(args: &[String])`, speaking JSON-RPC `initialize`, `tools/list`, `tools/call` on stdin/stdout and forwarding calls to the app channel.

- [ ] Test (in-process, pipe pair): `tools_list_matches_schemas`, `call_to_unlisted_tool_errors`, `app_not_running_gives_clear_error`.
- [ ] Implement; decide hand-written loop versus an MCP crate and say why in the commit. Run; commit.

### Task 6: App channel and pairing

**Files:** Create `src/window/llm/channel.rs`; modify `src/window/state.rs`.

**Interfaces:**
- Produces: `struct Channel` (local-only: named pipe or Unix socket, else loopback with a one-time key), `fn poll(&mut self) -> Vec<Incoming>`, and a pairing card the person must accept per client.

- [ ] Tests: `unpaired_client_is_refused`, `channel_not_reachable_from_other_hosts` (bind address check).
- [ ] Implement; run; commit.

### Task 7: Propose mode (diff cards)

**Files:** Create `src/window/llm/review.rs`.

**Interfaces:**
- Consumes: `validate`, `judge`. Produces: `struct Proposal { changes: Vec<Change>, diff: Vec<DiffLine> }`, apply through existing `Cmd`s; re-validated at apply time (Review Focus).

- [ ] Tests (`App::bare` style): `proposal_applies_only_on_click`, `slot_save_and_over_cap_raise_ask_even_when_approval_off`, `second_proposal_revalidated_after_first`, `replace_block_diff_lists_lost_assignments`.
- [ ] Implement; run; screenshot the card with `--screenshot`; commit.

### Task 8: Live mode, undo and kill switch

**Files:** Create `src/window/llm/live.rs`.

**Interfaces:**
- Produces: session-start copy of the loaded preset, `fn undo_all()`, the "LLM connected" bar with kill switch; live changes use `Cmd::SetParam`, `AddBlock`, `ReplaceBlock`, `SetEnabled`, edit buffer only.

- [ ] Tests with `fakepedal.rs`: `live_change_never_saves_to_slot`, `undo_all_restores_start_copy`, `kill_switch_drops_pending`, `disconnect_mid_session_falls_back_to_draft`.
- [ ] Implement; run; commit.

### Task 9: Drafts and Load to pedal

**Files:** Create `src/window/llm/drafts.rs`.

**Interfaces:**
- Produces: `create_draft` opens a new tab (`DocKind::Device`, origin `File`); "Load to pedal" asks for a slot, shows what is there, then calls `write_slot_guarded`.

- [ ] Tests: `draft_never_touches_library_files`, `load_asks_slot_and_backs_up_first` (fake pedal).
- [ ] Implement; run; commit.

### Task 10: Settings card and docs

**Files:** Modify `src/window/settings.rs`, `core/src/boxes/settings.rs`, `docs/ARCHITECTURE.md`, `AGENTS.md`; create `docs/LLM_BRIDGE.md` with the hardware checklist.

- [ ] Test: `old_settings_file_loads_with_llm_off`.
- [ ] Add the on/off switch for the feature, the "Approve each change" setting and the mode choice (Off, Propose, Live with limits, Offline), default Off; "LLM" card under Pedal or a new tab per the settings-page layout.
- [ ] Document the tools, caps (as unverified) and what was not tried on a pedal. Run fmt, clippy, tests; commit.

## Self-review

Spec coverage: connection (5, 6), tools (1), modes (7, 8, 9), limits (2), privacy and audit (4), examples (tests in 3, 7, 8, 9), settings (10). Added in the same pass: a test in Task 7 that with "Approve each change" off, a slot save and an over-cap raise still ask. Gap: example-request tests as end-to-end scripts are not a task; add them as part of Task 7 and 8 acceptance. Hardware caps stay unverified until a pedal test.
