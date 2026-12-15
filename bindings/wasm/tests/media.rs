//! A Screen rendition is passive page information, including in the agent's view.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use kition_kit::KitDocument;
use kition_media_isobmff::{Brand, Mp4Writer, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use kition_pdf_kit::PdfDocument;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use serde_json::json;
use std::io::Cursor;

fn movie(video: bool) -> Vec<u8> {
    let mut movie = Mp4Writer::new(Cursor::new(Vec::new()), WriterOptions::new(Brand::Mp4)).unwrap();
    let audio = movie.add_track(TrackConfig::new(SampleEntry::aac(vec![0x11, 0x90], 2, 48000), 48000)).unwrap();
    let mut tracks = vec![(audio, 48000)];
    if video {
        let picture = movie.add_track(TrackConfig::new(SampleEntry::jpeg(64, 32), 25)).unwrap();
        tracks.push((picture, 25));
    }
    for (track, duration) in tracks {
        movie.write_sample(track, WriteSample { data: &[1; 16], duration, composition_offset: 0, is_sync: true }).unwrap();
    }
    movie.finish().unwrap().into_inner()
}

fn screen(pdf: &mut Document, name: &str, mime: &str, stream: Option<ObjectId>, action: &str) -> Object {
    let mut spec = dictionary! { "Type" => "Filespec", "F" => Object::string_literal(name) };
    if let Some(id) = stream {
        spec.set("EF", dictionary! { "F" => id });
    }
    let spec = pdf.add_object(spec);
    let clip = dictionary! { "S" => "MCD", "CT" => Object::string_literal(mime), "D" => spec };
    let rendition = pdf.add_object(dictionary! { "S" => "MR", "C" => clip });
    let play = dictionary! { "S" => action, "OP" => 0, "R" => rendition };
    pdf.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Screen", "Rect" => vec![0.into(),0.into(),64.into(),32.into()], "A" => play })
        .into()
}

fn document(mut pdf: Document, annotations: Vec<Object>) -> PdfDocument {
    let pages = pdf.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for annots in [vec![], annotations] {
        let page = pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 320.into(), 240.into()],
            "Resources" => Dictionary::new(), "Annots" => annots
        });
        kids.push(page.into());
    }
    pdf.objects.insert(pages, dictionary! { "Type" => "Pages", "Count" => 2, "Kids" => kids }.into());
    let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    PdfDocument::open("clips.pdf", &bytes).unwrap()
}

#[test]
fn embedded_tracks_stay_on_their_page_in_both_views() {
    let mut pdf = Document::with_version("1.7");
    let video = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, movie(true)));
    let audio = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, movie(false)));
    let damaged = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, vec![0; 48]));
    let external = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "F" => Object::string_literal("outside.mp4") }, movie(true)));
    let filtered = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile", "Filter" => "FlateDecode" }, movie(true)));
    let annotations = vec![
        screen(&mut pdf, "missing.mp4", "video/mp4", None, "Rendition"),
        screen(&mut pdf, "damaged.mp4", "video/mp4", Some(damaged), "Rendition"),
        screen(&mut pdf, "external.mp4", "video/mp4", Some(external), "Rendition"),
        screen(&mut pdf, "compressed.mp4", "video/mp4", Some(filtered), "Rendition"),
        screen(&mut pdf, "script.mp4", "video/mp4", Some(video), "JavaScript"),
        screen(&mut pdf, "clip.mp4", "video/mp4", Some(video), "Rendition"),
        screen(&mut pdf, "audio.m4a", "audio/mp4", Some(audio), "Rendition"),
    ];
    let doc = document(pdf, annotations);
    let expected = json!([
        { "name": "clip.mp4", "mime": "video/mp4", "durationMs": 1000, "video": {"width":64, "height":32}, "audio": {"channels":2, "sampleRate":48000.0} },
        { "name": "audio.m4a", "mime": "audio/mp4", "durationMs": 1000, "video": null, "audio": {"channels":2, "sampleRate":48000.0} }
    ]);
    for view in [doc.inspect().unwrap(), doc.agent_inspect().unwrap()] {
        assert!(view["pages"][0].get("media").is_none());
        assert_eq!(view["pages"][1]["media"], expected);
    }
}

#[test]
fn repeated_screens_have_a_document_limit() {
    let mut pdf = Document::with_version("1.7");
    let id = pdf.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, movie(true)));
    let annotation = screen(&mut pdf, "clip.mov", "video/quicktime", Some(id), "Rendition");
    let doc = document(pdf, vec![annotation; 35]);
    assert_eq!(doc.agent_inspect().unwrap()["pages"][1]["media"].as_array().unwrap().len(), 32);
}
