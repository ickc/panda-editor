//! The frames between the server and the Site view's worker (DESIGN, "The
//! Site view", "The worker"): on the worker's standard input and output,
//! each a JSON head and a body of bytes, each length first (four bytes, big
//! endian), both bounded. Plain `std` and `serde_json`: the worker
//! (`src/bin/panda-site.rs`) compiles this file as its own, so that it
//! links nothing of the server's.
//!
//! The server asks (`id` a number of its own, answered with the same;
//! `site` the number `open` gave):
//! - `{"id":1,"op":"open","root":"blog","cache":"0a1b…"}` (the site's
//!   folder from the library's, its cache folder's name in the worker's
//!   CACHE) → `{"id":1,"ok":true,"site":1,"warnings":[…]}` or
//!   `{"id":1,"error":"…"}`;
//! - `{"id":2,"op":"preview","site":1,"source":"posts/a.md"}`, the text
//!   the body → `{"id":2,"ok":true}`, the page the body, or
//!   `{"id":2,"error":"…"}`; one at a time per site, in order (a thread of
//!   the site's: the others are answered meanwhile);
//! - `{"id":3,"op":"resource","site":1,"url":"a.css"}` →
//!   `{"id":3,"kind":"bytes"}` (the body), `{"id":3,"kind":"file",
//!   "path":"/…"}`, `{"id":3,"kind":"page","path":"/…"}` or
//!   `{"id":3,"kind":"none"}`;
//! - `{"id":4,"op":"page_url","site":1,"source":"posts/a.md"}` →
//!   `{"id":4,"url":"a/"}` (`null`: none);
//! - `{"id":5,"op":"warnings","site":1}` → `{"id":5,"warnings":[…]}`;
//! - `{"id":6,"op":"close","site":1}` → `{"id":6,"ok":true}`: the site let
//!   go (its config changed, or no view of it is left).
//!
//! The worker ends when its standard input closes (the server ended, or
//! let it go), its process group (a trusted site's filters) with it.

#![allow(dead_code)]

use std::io::{self, Read, Write};

use serde_json::Value;

/// The most a head may be.
pub const MAX_HEAD: usize = 1 << 20;
/// The most a body may be: a page (the server takes 32 MB of it), a text,
/// a theme's file.
pub const MAX_BODY: usize = 256 << 20;

/// One frame.
pub struct Frame {
    pub head: Value,
    pub body: Vec<u8>,
}

fn bad(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Writes one frame (and flushes).
pub fn write(w: &mut impl Write, head: &Value, body: &[u8]) -> io::Result<()> {
    let h = serde_json::to_vec(head).map_err(|e| bad(e.to_string()))?;
    if h.len() > MAX_HEAD || body.len() > MAX_BODY {
        return Err(bad(format!(
            "a frame too large ({} + {} bytes)",
            h.len(),
            body.len()
        )));
    }
    let mut out = Vec::with_capacity(8 + h.len() + body.len());
    out.extend_from_slice(&(h.len() as u32).to_be_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    w.write_all(&out)?;
    w.flush()
}

/// Reads one frame; `None` at the end of the stream before one begins.
pub fn read(r: &mut impl Read) -> io::Result<Option<Frame>> {
    let mut n = [0u8; 4];
    match r.read_exact(&mut n) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_be_bytes(n) as usize;
    if len > MAX_HEAD {
        return Err(bad(format!("a head of {len} bytes")));
    }
    let mut head = vec![0; len];
    r.read_exact(&mut head)?;
    r.read_exact(&mut n)?;
    let len = u32::from_be_bytes(n) as usize;
    if len > MAX_BODY {
        return Err(bad(format!("a body of {len} bytes")));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    let head = serde_json::from_slice(&head).map_err(|e| bad(e.to_string()))?;
    Ok(Some(Frame { head, body }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_and_back() {
        let mut buf = Vec::new();
        write(&mut buf, &serde_json::json!({"id": 1, "op": "open"}), b"").unwrap();
        write(&mut buf, &serde_json::json!({"id": 2}), b"body \0 bytes").unwrap();
        let mut r = &buf[..];
        let a = read(&mut r).unwrap().unwrap();
        assert_eq!(a.head["op"], "open");
        assert!(a.body.is_empty());
        let b = read(&mut r).unwrap().unwrap();
        assert_eq!(b.body, b"body \0 bytes");
        assert!(read(&mut r).unwrap().is_none());
    }

    #[test]
    fn bounds_and_damage() {
        // a head said to be larger than the bound: refused before reading
        let mut r = &((MAX_HEAD as u32 + 1).to_be_bytes())[..];
        assert!(read(&mut r).is_err());
        // cut short in the middle
        let mut buf = Vec::new();
        write(&mut buf, &serde_json::json!({"id": 1}), b"abc").unwrap();
        let mut r = &buf[..buf.len() - 1];
        assert!(read(&mut r).is_err());
        // not JSON
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u32.to_be_bytes());
        buf.extend_from_slice(b"{x");
        buf.extend_from_slice(&0u32.to_be_bytes());
        assert!(read(&mut &buf[..]).is_err());
    }
}
