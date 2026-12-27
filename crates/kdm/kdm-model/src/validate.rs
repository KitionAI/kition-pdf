//! The repair after an import, an undo or redo, a merge or a restore (`KitModel::validate`):
//! overlay entries of another epoch than the current one are deleted. Their object numbers belong
//! to another base than the KDM state's (a full save: redaction, security, sanitizing, a signature,
//! replaced it), so they mean nothing in it and cannot be kept; the session counts them
//! ([`crate::PdfSession::dropped`]). What would bring such entries is refused before it changes
//! anything: an undo or redo of a full rewrite under later edits ([`crate::PdfSession::stays`]), and
//! a draft of another base ([`crate::PdfSession::merged_state`]). An import brings none (a peer's
//! changes apply in one order and carry its own repair).
//!
//! Deterministic: the same state gives the same deletions.

use std::collections::BTreeSet;

use kition_kit::kdm::{ObjectId, Tx};
use serde_json::Value;

use crate::{KdmResult, root_id};

pub(crate) fn validate(tx: &mut Tx<'_>, changed: &BTreeSet<ObjectId>) -> KdmResult<bool> {
    let mut wrote = false;
    let root = root_id();
    if !changed.contains(&root) || !tx.exists(&root) {
        return Ok(wrote);
    }
    let epoch = tx.get(&root, "epoch")?.as_str().unwrap_or_default().to_owned();
    for (key, value) in tx.map_entries(&root, "overlay")? {
        let written_in = value.get("epoch").and_then(Value::as_str).unwrap_or_default().to_owned();
        if written_in != epoch {
            tx.map_delete(&root, "overlay", &key)?;
            wrote = true;
        }
    }
    Ok(wrote)
}
