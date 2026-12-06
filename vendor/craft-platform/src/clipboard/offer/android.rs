//! Custom PdfCraft Android patch: Android has arboard's in-process text clipboard only (the host
//! app bridges it to the system clipboard), so a copy is arboard's write alone and nothing else
//! is on offer.

use super::{Plan, arboard_write};
use crate::clipboard::types::ClipboardError;

pub(super) struct State;

impl State {
    pub(super) fn new() -> Self {
        State
    }

    pub(super) fn forget(&mut self) {}
}

pub(super) fn write(handle: &mut arboard::Clipboard, _state: &mut State, plan: &Plan<'_>, _owner: &[u8]) -> Result<usize, ClipboardError> {
    arboard_write(handle, plan).map(|(index, _)| index)
}

pub(super) fn rtf(_state: &mut State, _limit: u64) -> Result<Option<Vec<u8>>, ClipboardError> {
    Ok(None)
}

pub(super) fn formats(_state: &mut State) -> Vec<String> {
    Vec::new()
}

pub(super) fn owns(_state: &mut State, _owner: &[u8]) -> Option<bool> {
    None
}
