//! `kition-pdf`: the PDF kit for Kition's agent. The same document the in-page editor runs
//! (`kition-pdf-kit`), served headless over the Kit Protocol by `kition-headless`, as the kit's
//! `kit.json` declares it, with the object model
//! (`model.describe`, `model.batch`) over the document's change exchange, and `file.identity` and
//! `file.fork`: a PDF carries no Kition identity (document-data A1), so it answers none and forks as
//! the same bytes. The host owns every file (KHP A29): the kit reaches none by path, starts no
//! program and opens no connection.

use kition_headless::{FileIdentity, Headless, KitInfo};

const SANDBOXED: &[&str] = kition_pdf_kit::SANDBOXED;
/// `inspect()` keys about the editing session rather than the file.
const VOLATILE: &[&str] = kition_pdf_kit::EDITOR_STATE;

fn main() -> std::process::ExitCode {
    // Its fonts are files the kit brings, asked of the host once a document needs one.
    kition_pdf_kit::fonts_from_package();
    let kit = KitInfo::from_manifest(include_str!("../../../kit.json"), SANDBOXED, VOLATILE)
        .and_then(|kit| kit.with_resources(include_str!("../../../resources.lock.json")));
    let kit = match kit {
        Ok(kit) => kit,
        Err(error) => {
            eprintln!("kit: {error}");
            return std::process::ExitCode::from(2);
        }
    };
    // Every call this process serves is an agent's: its catalogue and answers name objects by id.
    kition_pdf_kit::serve_agents_only();
    let backend = Headless::<kition_pdf_kit::PdfDocument>::with_kdm_state_port(kit.clone())
        .with_comment_members()
        .with_file_identity(FileIdentity::NotEmbedded);
    kition_headless::serve_backend(&kit, backend)
}
