//! Rewriting a PDF can change every object number. When a live edit meets a rewrite,
//! remove and count the entries that still refer to the old file.

use std::collections::BTreeSet;

use kition_kit::kdm::{ObjectId, Tx};
use serde_json::Value;

use crate::{KdmResult, root_id};

pub(crate) fn drop_stale(tx: &mut Tx<'_>, changed: &BTreeSet<ObjectId>) -> KdmResult<u64> {
    let root = root_id();
    if !changed.contains(&root) || !tx.exists(&root) {
        return Ok(0);
    }
    let epoch = tx.get(&root, "epoch")?;
    let mut dropped = 0;
    for (key, value) in tx.map_entries(&root, "overlay")? {
        if value.get("epoch").and_then(Value::as_str) != epoch.as_str() {
            tx.map_delete(&root, "overlay", &key)?;
            dropped += 1;
        }
    }
    Ok(dropped)
}
