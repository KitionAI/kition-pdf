//! Kition PDF patch: Brotli data (RFC 7932) with the predictors of Flate.

use super::lzw_flate::{PredictorParams, apply_predictor};
use crate::object::Dict;
use alloc::vec;
use alloc::vec::Vec;
use brotli_decompressor::Decompressor;
use std::io::Read;

/// `limit` is the most bytes decoded (see `filter::decode_limit`). What was read before the data
/// is cut or damaged is kept.
pub(crate) fn decode(data: &[u8], params: &Dict<'_>, limit: usize) -> Option<Vec<u8>> {
    let mut decoder = Decompressor::new(data, 4096);
    let mut decoded = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    while decoded.len() < limit {
        let n = match decoder.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) if decoded.is_empty() => return None,
            Err(_) => {
                warn!("brotli stream is broken, keeping its beginning");
                break;
            }
        };
        let take = n.min(limit - decoded.len());
        decoded.extend_from_slice(chunk.get(..take)?);
    }
    if decoded.len() >= limit {
        warn!("brotli stream stopped at its decode limit of {limit} bytes");
    }
    apply_predictor(decoded, &PredictorParams::from_params(params))
}
