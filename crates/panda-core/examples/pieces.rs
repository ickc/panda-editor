//! What keeping large texts in pieces saves and costs (DESIGN.md, "The
//! history database"): each case is recorded twice, into a database that
//! keeps texts in pieces (schema 3) and into one that keeps every text
//! whole (as schemas 2 and 3 did), and the databases' growth and the time
//! of each save's `record` are compared. Then the time of `panda
//! export-git`'s stream of each. (That the streams are the same bytes is
//! `git_export.rs`'s test: here the versions' times differ.)
//!
//!     cargo run --release -p panda-core --example pieces [FOLDER]
//!
//! FOLDER is where the databases go (default: the system's temporary
//! folder); they are removed at the end. The whole databases need about
//! 2.3 GB there for a moment.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use panda_core::git_export;
use panda_core::history::{History, Origin, pieces};
use sha2::{Digest, Sha256};

fn main() {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let dir = tempfile::tempdir_in(dir).expect("a temporary folder");

    // 1. A notebook of 20 MB (100 code cells, each with a PNG of 150 KB
    // as base64), saved 100 times, one cell's source changed each time.
    let mut nb = Notebook::new(100, 150_000);
    let first = nb.bytes();
    println!(
        "a notebook of {:.1} MB: {} pieces",
        mb(first.len()),
        pieces::CUTTER.cut(&first).count()
    );
    let saves: Vec<Vec<u8>> = (0..100)
        .map(|i| {
            nb.edit(i * 37 % 100, i);
            nb.bytes()
        })
        .collect();
    let (h, w) = case(&dir, "notebook", "n.ipynb", &first, &saves);
    let t = Instant::now();
    let cuts = pieces::CUTTER.cut(&first).count();
    let cut = t.elapsed();
    let t = Instant::now();
    let _ = Sha256::digest(&first);
    let sha = t.elapsed();
    println!(
        "  cutting 20 MB alone: {} ({cuts} pieces); its SHA-256 alone: {}",
        ms(cut),
        ms(sha)
    );
    export("in pieces", &h);
    export("whole", &w);
    drop((h, w));

    // 2. A note of 100 KB saved 1,000 times, a line changed each time.
    let mut note: Vec<u8> = (0..2000)
        .flat_map(|i| {
            format!("Line {i:04} of the note, some words to make it longer.\n").into_bytes()
        })
        .collect();
    note.truncate(100_000);
    let saves: Vec<Vec<u8>> = (0..1000)
        .map(|i| {
            let at = (i * 6_151) % 99_000;
            note[at] = b'a' + (i % 26) as u8;
            note.clone()
        })
        .collect();
    case(&dir, "note", "n.md", &note, &saves);

    // 3. Data whose every byte changes at each save (compressed): 20
    // saves of 8 MB.
    let saves: Vec<Vec<u8>> = (0..20).map(|i| noise(8 << 20, i + 100)).collect();
    case(&dir, "compressed", "d.bin", &noise(8 << 20, 99), &saves);
}

/// Records `first` then each of `saves` into a database of each kind;
/// prints their growth and the times. Returns the database in pieces.
fn case(
    dir: &tempfile::TempDir,
    name: &str,
    path: &str,
    first: &[u8],
    saves: &[Vec<u8>],
) -> (History, History) {
    println!("{name}: the first version, then {} saves", saves.len());
    let mut out = Vec::new();
    for (kind, whole_max) in [("pieces", None), ("whole", Some(usize::MAX))] {
        let mut h = History::open(&dir.path().join(format!("{name}-{kind}.sqlite"))).unwrap();
        if let Some(n) = whole_max {
            h.keep_whole_up_to(n);
        }
        h.record(path, first, Origin::Opened).unwrap();
        let start = h.sizes().unwrap().file_bytes;
        let mut times = Vec::new();
        for s in saves {
            let t = Instant::now();
            h.record(path, s, Origin::Saved).unwrap();
            times.push(t.elapsed());
        }
        let s = h.sizes().unwrap();
        let grew = s.file_bytes - start;
        times.sort();
        println!(
            "  {kind:6}: the database {:.1} MB after the first version, grew {:.2} MB ({:.1} KB a \
             save); a save's record: median {}, slowest {}; {} pieces",
            mb(start as usize),
            mb(grew as usize),
            grew as f64 / saves.len() as f64 / 1e3,
            ms(times[times.len() / 2]),
            ms(times[times.len() - 1]),
            s.pieces,
        );
        out.push(h);
    }
    let whole = out.pop().unwrap();
    (out.pop().unwrap(), whole)
}

/// The export of `h`, three times: its time and its size (its bytes
/// hashed on the way, as `git fast-import` would read them).
fn export(kind: &str, h: &History) {
    let mut runs = Vec::new();
    for _ in 0..3 {
        let mut sink = Hashing(Sha256::new(), 0);
        let t = Instant::now();
        git_export::write_stream(h, &mut sink, git_export::DEFAULT_IDENTITY).unwrap();
        runs.push((t.elapsed(), sink.1));
    }
    for (time, bytes) in &runs {
        println!(
            "  export-git of the history kept {kind}: {:.1} MB in {}",
            mb(*bytes),
            ms(*time),
        );
    }
}

struct Hashing(Sha256, usize);

impl Write for Hashing {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        self.1 += buf.len();
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A notebook in nbformat 4's own formatting: a Markdown cell and a code
/// cell with an image, `cells` times.
struct Notebook {
    sources: Vec<String>,
    images: Vec<String>,
}

impl Notebook {
    fn new(cells: usize, image: usize) -> Notebook {
        Notebook {
            sources: (0..cells)
                .map(|i| format!("fig, ax = plt.subplots()\nax.plot(x[{i}], y[{i}])"))
                .collect(),
            images: (0..cells)
                .map(|i| base64(&noise(image, i as u64)))
                .collect(),
        }
    }

    fn edit(&mut self, cell: usize, i: usize) {
        self.sources[cell].push_str(&format!("\nax.set_title('edit {i}')"));
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = String::from("{\n \"cells\": [\n");
        for (i, (source, image)) in self.sources.iter().zip(&self.images).enumerate() {
            let lines: Vec<String> = source
                .split_inclusive('\n')
                .map(|l| serde_json::to_string(l).unwrap())
                .collect();
            if i > 0 {
                out.push_str(",\n");
            }
            out.push_str(&format!(
                "  {{\n   \"cell_type\": \"markdown\",\n   \"metadata\": {{}},\n   \"source\": [\n    \
                 \"## Figure {i}\\n\",\n    \"\\n\",\n    \"What the figure shows, in a sentence or two.\"\n   \
                 ]\n  }},\n  {{\n   \"cell_type\": \"code\",\n   \"execution_count\": {i},\n   \
                 \"metadata\": {{}},\n   \"outputs\": [\n    {{\n     \"data\": {{\n      \
                 \"image/png\": \"{image}\\n\",\n      \"text/plain\": [\n       \"<Figure size \
                 640x480 with 1 Axes>\"\n      ]\n     }},\n     \"metadata\": {{}},\n     \
                 \"output_type\": \"display_data\"\n    }}\n   ],\n   \"source\": [\n    {}\n   ]\n  }}",
                lines.join(",\n    ")
            ));
        }
        out.push_str(
            "\n ],\n \"metadata\": {\n  \"kernelspec\": {\n   \"display_name\": \"Python 3\",\n   \
             \"language\": \"python\",\n   \"name\": \"python3\"\n  }\n },\n \"nbformat\": 4,\n \
             \"nbformat_minor\": 5\n}\n",
        );
        out.into_bytes()
    }
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len() / 3 * 4 + 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(char::from(A[(n >> (18 - 6 * k) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn mb(n: usize) -> f64 {
    n as f64 / 1e6
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1e3)
}
