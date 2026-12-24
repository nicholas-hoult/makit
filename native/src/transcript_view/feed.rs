//! One incremental poll of a session file (shared by the transcript viewer panel and the rearrangeable view).
//!
//! `poll` runs on a background thread: the reader reads newly appended complete lines, changed Items are cloned and handed to the foreground, which never touches the reader.

use makit_core::transcript::{Changes, Item, TranscriptReader};

/// Result of one background-thread `poll()`: Items are already cloned, the foreground never touches the reader
pub struct Poll {
    pub changes: Changes,
    pub total: usize,
    pub appended: Vec<Item>,
    pub updated: Vec<(usize, Item)>,
}

pub fn poll(reader: &mut TranscriptReader) -> std::io::Result<Poll> {
    let changes = reader.poll()?;
    let appended = changes.appended.clone().map(|i| reader.item(i).clone()).collect();
    let updated = changes.updated.iter().map(|&i| (i, reader.item(i).clone())).collect();
    Ok(Poll { total: reader.len(), changes, appended, updated })
}
