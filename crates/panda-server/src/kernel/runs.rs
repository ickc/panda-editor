//! The cells a notebook's kernel runs or will run (DESIGN, "Power mode: a
//! Jupyter server"), as a document keeps them: each run (a "job") at its
//! cell's place in the carrier, followed through every change of the
//! carrier, so that an output never lands in another cell. Compiled in
//! every build (a restricted build never makes a job).

use std::sync::atomic::{AtomicU64, Ordering};

use panda_core::notebook::Notebook;
use panda_core::protocol::CellRun;

/// A run of one cell, named across the whole server.
pub type Job = u64;

/// A new job's name.
pub fn new_job() -> Job {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The jobs of one notebook, in order: the running one (if any) first,
/// then those queued. A job whose cell is gone (removed while it ran or
/// waited) has no cell.
#[derive(Clone, Debug, Default)]
pub struct Runs {
    jobs: Vec<(Job, Option<usize>, CellRun)>,
}

impl Runs {
    /// What the kernel does with the carrier's cell `cell`.
    pub fn mark(&self, cell: usize) -> Option<CellRun> {
        self.jobs
            .iter()
            .find(|(_, c, _)| *c == Some(cell))
            .map(|(_, _, r)| *r)
    }

    /// Whether `cell` is running or queued already.
    pub fn has(&self, cell: usize) -> bool {
        self.mark(cell).is_some()
    }

    /// The marks of every cell, for the styling (which cannot hold the
    /// document's lock).
    pub fn marks(&self) -> Vec<(usize, CellRun)> {
        self.jobs
            .iter()
            .filter_map(|(_, c, r)| c.map(|c| (c, *r)))
            .collect()
    }

    pub fn queue(&mut self, job: Job, cell: usize) {
        self.jobs.push((job, Some(cell), CellRun::Queued));
    }

    /// `job` runs now: its cell, or `None` when it is gone (the job is
    /// then forgotten).
    pub fn start(&mut self, job: Job) -> Option<usize> {
        let i = self.jobs.iter().position(|(j, _, _)| *j == job)?;
        match self.jobs[i].1 {
            Some(cell) => {
                self.jobs[i].2 = CellRun::Running;
                Some(cell)
            }
            None => {
                self.jobs.remove(i);
                None
            }
        }
    }

    /// The cell of `job` in the carrier now (`None`: gone, or no such job).
    pub fn cell_of(&self, job: Job) -> Option<usize> {
        self.jobs
            .iter()
            .find(|(j, _, _)| *j == job)
            .and_then(|(_, c, _)| *c)
    }

    pub fn end(&mut self, job: Job) {
        self.jobs.retain(|(j, _, _)| *j != job);
    }

    /// Forgets the jobs queued (an interrupt, an error, a restart); the
    /// running one stays.
    pub fn clear_queued(&mut self) -> usize {
        let before = self.jobs.len();
        self.jobs.retain(|(_, _, r)| *r == CellRun::Running);
        before - self.jobs.len()
    }

    pub fn clear(&mut self) {
        self.jobs.clear();
    }

    /// How many run (0 or 1) and wait.
    pub fn counts(&self) -> (u32, u32) {
        let running = self
            .jobs
            .iter()
            .filter(|(_, _, r)| *r == CellRun::Running)
            .count();
        (running as u32, (self.jobs.len() - running) as u32)
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }

    /// The carrier was replaced by a save: `from` gives, for each cell of
    /// the new one, the cell of the old one it is (`Saved::from`). A cell
    /// with no place in the new one is gone.
    pub fn follow_save(&mut self, from: &[Option<usize>]) {
        let mut to = std::collections::HashMap::new();
        for (new, old) in from.iter().enumerate() {
            if let Some(old) = old {
                to.insert(*old, new);
            }
        }
        for (_, cell, _) in &mut self.jobs {
            *cell = cell.and_then(|c| to.get(&c).copied());
        }
    }

    /// The carrier was replaced by another file (a change from outside, a
    /// restore): each cell is found again by its identifier (nbformat
    /// 4.5), else by its kind and source when exactly one cell of the new
    /// file has them; else it is gone.
    pub fn follow_file(&mut self, old: &Notebook, new: &Notebook) {
        for (_, cell, _) in &mut self.jobs {
            *cell = cell.and_then(|c| found_again(old, new, c));
        }
    }
}

/// The cell of `new` that is `old`'s cell `c`, if one can be told.
pub fn found_again(old: &Notebook, new: &Notebook, c: usize) -> Option<usize> {
    if let Some(id) = old.cell_id(c) {
        let mut hits = (0..new.len()).filter(|&k| new.cell_id(k) == Some(id));
        if let (Some(k), None) = (hits.next(), hits.next()) {
            return Some(k);
        }
    }
    let cell = old.cell(c)?;
    let mut hits = (0..new.len()).filter(|&k| new.cell(k) == Some(cell));
    match (hits.next(), hits.next()) {
        (Some(k), None) => Some(k),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_follow_their_cells_through_a_save() {
        let mut r = Runs::default();
        r.queue(1, 2);
        r.queue(2, 4);
        assert_eq!(r.start(1), Some(2));
        assert_eq!(r.counts(), (1, 1));
        // a cell inserted at 0, cell 3 removed: 2 → 3, 4 → 4
        r.follow_save(&[None, Some(0), Some(1), Some(2), Some(4)]);
        assert_eq!((r.cell_of(1), r.cell_of(2)), (Some(3), Some(4)));
        assert_eq!(r.mark(3), Some(CellRun::Running));
        // the running cell removed
        r.follow_save(&[Some(0), Some(1), Some(2), Some(4)]);
        assert_eq!((r.cell_of(1), r.cell_of(2)), (None, Some(3)));
        assert_eq!(r.clear_queued(), 1);
        assert_eq!(r.counts(), (1, 0));
        r.end(1);
        assert!(r.is_empty());
    }

    #[test]
    fn a_queued_job_whose_cell_went_is_forgotten_when_it_would_start() {
        let mut r = Runs::default();
        r.queue(7, 0);
        r.follow_save(&[None]);
        assert_eq!(r.start(7), None);
        assert!(r.is_empty());
    }

    #[test]
    fn cells_found_again_in_another_file() {
        let nb = |cells: &str| {
            Notebook::read(
                format!(r#"{{"cells":[{cells}],"metadata":{{}},"nbformat":4,"nbformat_minor":5}}"#)
                    .into_bytes(),
            )
            .unwrap()
        };
        let code = |id: &str, src: &str| {
            format!(
                r#"{{"cell_type":"code","id":"{id}","metadata":{{}},"source":"{src}","outputs":[],"execution_count":null}}"#
            )
        };
        let old = nb(&[code("a", "x"), code("b", "y"), code("c", "y")].join(","));
        // by identifier, wherever it went and whatever its source
        let new = nb(&[code("c", "z"), code("a", "x2"), code("b", "y")].join(","));
        assert_eq!(found_again(&old, &new, 0), Some(1));
        assert_eq!(found_again(&old, &new, 2), Some(0));
        // without identifiers: by a source found once only
        let old = nb(&[code("", "x"), code("", "y"), code("", "y")]
            .join(",")
            .replace(r#""id":"","#, ""));
        let new = nb(
            &[code("", "q"), code("", "x"), code("", "y"), code("", "y")]
                .join(",")
                .replace(r#""id":"","#, ""),
        );
        assert_eq!(found_again(&old, &new, 0), Some(1));
        assert_eq!(found_again(&old, &new, 1), None);
    }
}
