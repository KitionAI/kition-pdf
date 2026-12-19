//! The identity a PDF carries (`file.identity`, `file.fork`): the document id in its information
//! dictionary (`kdm_model::identity`), written by the kit's first save of the file. The protocol
//! reads identities as an embedded KDM state, so the kit answers with a KDM state that holds only that
//! id (no content: the file is the content), and a fork writes the copy's new id into the file as
//! one incremental update. A file another program wrote (or one certified to allow no change, or
//! one protected by a password) carries none, and forks as the same bytes.

use std::sync::Arc;

use kdm_model::PdfModel;
use kdm_model::kition_kit::kdm::{ActorId, KdmState, Schema};
use kdm_model::kition_kit::session::KitModel;
use kition_headless::EmbeddedKdmState;
use kition_kit_server::{ErrorReason, RpcError};

pub struct InfoDocId;

fn unreadable(error: impl std::fmt::Display) -> RpcError {
    RpcError::kit_detail(ErrorReason::UnsupportedFormat, format!("not a PDF this kit reads: {error}"))
}

impl EmbeddedKdmState for InfoDocId {
    fn schema(&self) -> Arc<Schema> {
        PdfModel::schema()
    }

    fn kdm_state(&self, file: &[u8]) -> Result<Option<Vec<u8>>, RpcError> {
        let Some(id) = kdm_model::identity::embedded_in(file).map_err(unreadable)? else { return Ok(None) };
        let kdm_state = KdmState::create(self.schema(), id, ActorId::random()).map_err(|error| RpcError::internal(error.to_string()))?;
        kdm_state.content_snapshot().map(Some).map_err(|error| RpcError::internal(error.to_string()))
    }

    fn replace(&self, file: &[u8], snapshot: &[u8]) -> Result<Vec<u8>, RpcError> {
        let id = KdmState::load(self.schema(), snapshot, ActorId::random()).map_err(|error| RpcError::internal(error.to_string()))?.doc_id();
        kdm_model::identity::with_doc_id(file, id).map_err(unreadable)
    }
}
