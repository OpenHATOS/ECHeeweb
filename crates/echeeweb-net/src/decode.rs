//! Content decoding (`Content-Encoding`) with a limit on the decoded size.
//!
//! The limit protects against decompression bombs: a small compressed body
//! can expand to a very large one.

use std::io::{self, Read, Write};

use crate::client::NetError;

/// A writer that fails when more than `max` bytes are written.
struct Limited {
    buf: Vec<u8>,
    max: usize,
    exceeded: bool,
}

impl Write for Limited {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.max {
            self.exceeded = true;
            return Err(io::Error::other("decoded body too large"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Decodes `body` with the `Content-Encoding` values in `encodings`, in the
/// order the server applied them. The decoded size is at most `max` bytes.
pub(crate) fn decode(body: Vec<u8>, encodings: &[String], max: usize) -> Result<Vec<u8>, NetError> {
    let mut current = body;
    // The header lists the codings in the order they were applied, so the
    // decoder undoes them from the last one to the first.
    for encoding in encodings.iter().rev() {
        let token = encoding.trim().to_ascii_lowercase();
        current = match token.as_str() {
            "" | "identity" => current,
            "gzip" | "x-gzip" => run(flate2::read::GzDecoder::new(&current[..]), max)?,
            "deflate" => match run(flate2::read::ZlibDecoder::new(&current[..]), max) {
                Ok(out) => out,
                // Some servers send raw deflate data without the zlib header.
                Err(_) => run(flate2::read::DeflateDecoder::new(&current[..]), max)?,
            },
            "br" => run(brotli::Decompressor::new(&current[..], 4096), max)?,
            "zstd" => run(
                ruzstd::decoding::StreamingDecoder::new_with_max_window_size(
                    &current[..],
                    max.clamp(1024 * 1024, 32 * 1024 * 1024) as u64,
                )
                .map_err(io::Error::other)
                .map_err(NetError::Decode)?,
                max,
            )?,
            other => return Err(NetError::UnsupportedEncoding(other.to_owned())),
        };
    }
    if current.len() > max {
        return Err(NetError::BodyTooLarge);
    }
    Ok(current)
}

fn run<R: Read>(mut reader: R, max: usize) -> Result<Vec<u8>, NetError> {
    let mut out = Limited {
        buf: Vec::new(),
        max,
        exceeded: false,
    };
    match io::copy(&mut reader, &mut out) {
        Ok(_) => Ok(out.buf),
        Err(_) if out.exceeded => Err(NetError::BodyTooLarge),
        Err(e) => Err(NetError::Decode(e)),
    }
}
