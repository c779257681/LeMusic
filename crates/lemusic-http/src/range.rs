use std::path::Path;

use bytes::Bytes;
use futures_util::stream;
use http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use http::{HeaderMap, Method, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::Frame;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

pub type HttpBody = BoxBody<Bytes, std::io::Error>;

pub fn empty_body() -> HttpBody {
    Full::new(Bytes::new())
        .map_err(|never| match never {})
        .boxed()
}

pub fn full_body(bytes: impl Into<Bytes>) -> HttpBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

/// Parse a single RFC 9110 byte range header: `bytes=start-end`, `bytes=start-`, or `bytes=-suffix`
pub fn parse_byte_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header.strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        // Suffix byte range: bytes=-500
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix);
        return Some((start, total_len - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.is_empty() {
        total_len - 1
    } else {
        let parsed_end: u64 = end_s.parse().ok()?;
        if parsed_end < start {
            return None;
        }
        parsed_end.min(total_len - 1)
    };
    Some((start, end))
}

/// Serve a cached audio file with full HTTP 206 Partial Content Range support (iOS Safari compatible)
pub async fn serve_audio_file_range(
    path: &Path,
    mime_type: &str,
    method: &Method,
    headers: &HeaderMap,
) -> Result<Response<HttpBody>, std::io::Error> {
    let meta = tokio::fs::metadata(path).await?;
    let total_len = meta.len();

    let range_hdr = headers.get(RANGE).and_then(|v| v.to_str().ok());
    let (status, start, end) = if let Some(rh) = range_hdr {
        match parse_byte_range(rh, total_len) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                return Ok(Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(ACCEPT_RANGES, "bytes")
                    .header(CONTENT_RANGE, format!("bytes */{total_len}"))
                    .body(empty_body())
                    .unwrap());
            }
        }
    } else {
        (StatusCode::OK, 0, total_len.saturating_sub(1))
    };

    let content_len = if total_len == 0 {
        0
    } else {
        end - start + 1
    };

    let mut builder = Response::builder()
        .status(status)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_TYPE, mime_type)
        .header(CONTENT_LENGTH, content_len.to_string())
        .header("cache-control", "private, max-age=3600");

    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(CONTENT_RANGE, format!("bytes {start}-{end}/{total_len}"));
    }

    if *method == Method::HEAD || content_len == 0 {
        return Ok(builder.body(empty_body()).unwrap());
    }

    let mut file = File::open(path).await?;
    if start > 0 {
        file.seek(SeekFrom::Start(start)).await?;
    }

    let chunk_stream = stream::unfold((file, content_len), |(mut f, remaining)| async move {
        if remaining == 0 {
            return None;
        }
        let to_read = remaining.min(64 * 1024) as usize;
        let mut buf = vec![0u8; to_read];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                let next_rem = remaining.saturating_sub(n as u64);
                Some((Ok(Frame::data(Bytes::from(buf))), (f, next_rem)))
            }
            Err(e) => Some((Err(e), (f, 0))),
        }
    });

    Ok(builder
        .body(BodyExt::boxed(StreamBody::new(chunk_stream)))
        .unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_range_parsing_covers_standard_and_edge_cases() {
        assert_eq!(parse_byte_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_byte_range("bytes=50-", 100), Some((50, 99)));
        assert_eq!(parse_byte_range("bytes=50-500", 100), Some((50, 99)));
        assert_eq!(parse_byte_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_byte_range("bytes=-200", 100), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=100-", 100), None);
        assert_eq!(parse_byte_range("bytes=10-5", 100), None);
        assert_eq!(parse_byte_range("bytes=-", 100), None);
        assert_eq!(parse_byte_range("bytes=-0", 100), None);
    }
}
