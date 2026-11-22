//! What durability costs on this machine: the time of one SQLite commit of
//! a small row (an update of the journal), in WAL mode, with
//! `synchronous = FULL` (flushed to the disk at each commit) and `NORMAL`
//! (written to the system, flushed at checkpoints), and of a plain file
//! write with `sync_data`. DESIGN.md's integrity rule 3 cites the numbers.
//!
//!     cargo run --release -p panda-core --example durability [FOLDER]
//!
//! FOLDER is where the test database goes (default: the system's temporary
//! folder; give one on the disk the data folder is on).

use std::io::Write;
use std::time::{Duration, Instant};

fn main() -> rusqlite::Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let path = dir.join(format!("panda-durability-{}.sqlite", std::process::id()));
    let row = "x".repeat(100);
    for sync in ["FULL", "NORMAL"] {
        let db = rusqlite::Connection::open(&path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", sync)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS t (k INTEGER PRIMARY KEY, v TEXT)")?;
        for rows in [1, 8] {
            let mut times = Vec::new();
            for _ in 0..300 {
                let t = Instant::now();
                let tx = db.unchecked_transaction()?;
                for _ in 0..rows {
                    tx.execute("INSERT INTO t (v) VALUES (?1)", [&row])?;
                }
                tx.commit()?;
                times.push(t.elapsed());
            }
            report(
                &format!("SQLite WAL, synchronous={sync}, {rows} row(s) a commit"),
                times,
            );
        }
    }
    let file = dir.join(format!("panda-durability-{}.bin", std::process::id()));
    let mut f = std::fs::File::create(&file).expect("a file in FOLDER");
    let mut times = Vec::new();
    for _ in 0..300 {
        let t = Instant::now();
        f.write_all(row.as_bytes()).expect("write");
        f.sync_data().expect("sync");
        times.push(t.elapsed());
    }
    report("a file: write 100 bytes, then sync_data", times);
    for p in [
        path.clone(),
        path.with_extension("sqlite-wal"),
        path.with_extension("sqlite-shm"),
        file,
    ] {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize].as_secs_f64() * 1000.0;
    println!(
        "{what}: median {:.3} ms, 90% {:.3} ms, 99% {:.3} ms, slowest {:.3} ms",
        at(0.5),
        at(0.9),
        at(0.99),
        at(1.0)
    );
}
