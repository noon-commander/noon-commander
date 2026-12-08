//! The directories a job keeps open to read and remove what is in them, so that a directory
//! swapped for a symlink meanwhile keeps what that leads to (ADR 0136).

use noc_vfs::{Vfs, VfsError};

use crate::job::{Decision, Reporter, Step};

/// A directory on the way down from a target.
#[derive(Clone)]
pub(crate) enum Held<D> {
    Open(D),
    /// Gone, with all that was in it.
    Gone,
    /// Not opened, as the user skipped it: it stays, with all in it.
    Kept,
}

/// The directories open from a target down, to read and remove in, by the indexes of their
/// entries in a job's list.
/// Its entries come a directory at a time, and all within a directory together, so each is
/// opened once, in the one above, and closed once the job is past it.
pub(crate) struct OpenDirs<V: Vfs>(Vec<(usize, Held<V::Dir>)>);

impl<V: Vfs> OpenDirs<V> {
    pub(crate) fn new() -> Self {
        Self(Vec::new())
    }

    /// Closes them all, as a target goes by its path.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// The directory of the entries of `dir`: of those open, the ones on the way there stay,
    /// and the rest close; then the ones still to open open, each in the one above, as `path`
    /// names them and `parent` tells the one above. One that cannot be opened asks `reporter`,
    /// with its path as `report` gives it, and ends the way. `None` once aborted.
    pub(crate) async fn reach<'p, L>(
        &mut self,
        vfs: &V,
        reporter: &mut Reporter<L>,
        report: &(dyn Fn(&V::Path) -> L + Sync),
        dir: usize,
        parent: impl Fn(usize) -> Option<usize>,
        path: impl Fn(usize) -> &'p V::Path,
    ) -> Option<&Held<V::Dir>> {
        if self.0.last().is_none_or(|&(at, _)| at != dir) {
            let mut way = vec![dir];
            let mut at = dir;
            while let Some(above) = parent(at) {
                way.push(above);
                at = above;
            }
            way.reverse();
            let kept = self
                .0
                .iter()
                .zip(&way)
                .take_while(|((at, _), want)| at == *want)
                .count();
            self.0.truncate(kept);
            for &at in &way[kept..] {
                let above = match self.0.last() {
                    None => None,
                    Some((_, Held::Open(above))) => Some(above),
                    Some(_) => break,
                };
                let held = loop {
                    match vfs.open_dir(above, path(at)).await {
                        Ok(opened) => break Held::Open(opened),
                        Err(VfsError::NotFound(..)) => break Held::Gone,
                        Err(error) => match reporter.ask(report(path(at)), Step::List, error).await
                        {
                            Decision::Retry => {}
                            Decision::Skip => break Held::Kept,
                            Decision::Abort => return None,
                        },
                    }
                };
                self.0.push((at, held));
            }
        }
        self.0.last().map(|(_, held)| held)
    }
}
