use std::sync::Arc;
use crate::state::Shared;

pub fn parse(_text: &str) -> Option<(u32, u32)> { None }
pub fn normalize(text: &str) -> String { text.to_string() }
pub fn run(_shared: Arc<Shared>) {}