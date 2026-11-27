//! A 50 MB notebook (images as outputs, made up here): the time and memory
//! to read it, to give its text, to put a one-cell edit back, to list a
//! cell's outputs and decode an image (DESIGN, "Notebooks: the text and
//! the file").
//!
//!     cargo run --release -p panda-core --example notebook [MB]

use std::time::Instant;

use panda_core::notebook::Notebook;

/// Peak and current resident memory, from Linux's `/proc` (else none).
fn memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|kb| kb.parse::<u64>().ok())
            .map_or("?".to_string(), |kb| format!("{} MB", kb / 1024))
    };
    format!("resident {}, peak {}", field("VmRSS:"), field("VmHWM:"))
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() / 3 * 4 + 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn main() {
    let mb: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(50);
    // 200 cells: Markdown and code by turns, each code cell with an image
    // (pseudo-random bytes, so that nothing compresses them away)
    let cells = 200;
    let image_bytes = mb * 1_000_000 / (cells / 2) * 3 / 4;
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut json = String::from("{\n \"cells\": [\n");
    for i in 0..cells {
        if i > 0 {
            json.push_str(",\n");
        }
        if i % 2 == 0 {
            json.push_str(&format!(
                "  {{\n   \"cell_type\": \"markdown\",\n   \"id\": \"m{i:07}\",\n   \"metadata\": {{}},\n   \"source\": [\n    \"## Section {i}\\n\",\n    \"\\n\",\n    \"Some prose about the figure below.\"\n   ]\n  }}"
            ));
        } else {
            let mut img = vec![0u8; image_bytes];
            for b in img.iter_mut() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *b = seed as u8;
            }
            img[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            json.push_str(&format!(
                "  {{\n   \"cell_type\": \"code\",\n   \"execution_count\": {i},\n   \"id\": \"c{i:07}\",\n   \"metadata\": {{}},\n   \"outputs\": [\n    {{\n     \"data\": {{\n      \"image/png\": \"{}\",\n      \"text/plain\": [\n       \"<Figure size 640x480>\"\n      ]\n     }},\n     \"metadata\": {{}},\n     \"output_type\": \"display_data\"\n    }}\n   ],\n   \"source\": [\n    \"import matplotlib.pyplot as plt\\n\",\n    \"plt.plot(range({i}))\"\n   ]\n  }}",
                base64(&img)
            ));
        }
    }
    json.push_str("\n ],\n \"metadata\": {\n  \"kernelspec\": {\n   \"display_name\": \"Python 3\",\n   \"language\": \"python\",\n   \"name\": \"python3\"\n  }\n },\n \"nbformat\": 4,\n \"nbformat_minor\": 5\n}\n");
    let bytes = json.into_bytes();
    println!(
        "notebook: {:.1} MB, {cells} cells; {}",
        bytes.len() as f64 / 1e6,
        memory()
    );

    let t = Instant::now();
    let nb = Notebook::read(bytes).unwrap();
    println!("read (with its text): {:?}; {}", t.elapsed(), memory());

    let t = Instant::now();
    let text = nb.text().to_string();
    println!("text: {} bytes, {:?}", text.len(), t.elapsed());

    let edited = text.replacen("plt.plot(range(101))", "plt.plot(range(101), 'o')", 1);
    let t = Instant::now();
    let saved = nb.with_text(&edited).unwrap();
    println!(
        "one cell edited, put back: {:?} (changed {}, {} bytes); {}",
        t.elapsed(),
        saved.changed,
        saved.notebook.bytes().len(),
        memory()
    );

    let t = Instant::now();
    let same = nb.with_text(&text).unwrap();
    println!(
        "unedited text put back: {:?} (changed {})",
        t.elapsed(),
        same.changed
    );

    let t = Instant::now();
    let outputs = nb.outputs(101).unwrap();
    println!("a cell's outputs (with their hashes): {:?}", t.elapsed());
    let t = Instant::now();
    let image = nb.image(101, 0, "image/png").unwrap();
    println!("an image decoded: {} bytes, {:?}", image.len(), t.elapsed());
    assert_eq!(outputs.outputs.len(), 1);
    println!("end; {}", memory());
}
