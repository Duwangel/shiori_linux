use std::sync::Arc;
use serde_json::{json, Value};
use crate::state::Shared;

pub fn key_on(_cfg: &crate::config::Config) -> bool { false }
pub fn replay_length(_cfg: &crate::config::Config) -> u64 { 0 }
pub fn is_recording() -> bool { false }
pub fn state() -> Value { json!({ "recording": false }) } // recheck
pub fn toggle(_shared: &Arc<Shared>) {}
pub fn start_replay_watch(_shared: &Arc<Shared>) {}
pub fn save_replay(_shared: &Arc<Shared>) {}
pub fn stop_on_exit() {}