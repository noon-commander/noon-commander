//! Making links to entries: symlinks, by absolute or relative paths, and hard links.

use std::io;

use noc_vfs::{FileKind, Metadata, Vfs, VfsError, VfsPath};

use crate::copy::temporary_name;
use crate::free_name::{free_name, numbered};
use crate::job::{Choice, Conflict, Decision, Event, Outcome, Progress, Reporter, Rest, Step};
use crate::rename::{RenameError, put_back, rename};
use crate::spelling::spelled_otherwise;

/// What a link job makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A symlink that holds the path of its source as the job was given it.
    Symlink,
    /// A symlink that holds the path to its source from the directory of the link, both with
    /// the symlinks on the way resolved, as `ln -sr` writes it.
    RelativeSymlink,
    /// Another name of its source.
    HardLink,
}

/// What every later taken name gets, after an answer for all of them.
enum Same<P> {
    Overwrite,
    Skip,
    /// A free name in this directory.
    Rename(P),
}

/// What to do about a taken name.
enum Next<P> {
    /// Replace what is there, as it was found.
    Replace(Metadata),
    Skip,
    /// Make the link at this path instead.
    To(P),
}

/// Why one attempt at a link did not work.
enum Stop<P> {
    Failed(P, Step, VfsError),
    /// Cancelled, or Abort.
    Aborted,
}

/// Why the job stopped early.
struct Aborted;

/// Makes links of `kind` to `sources` at `target`, all on `vfs`. If `target` is a directory,
/// or a symlink to one, the links go into it under the names of their sources; otherwise a
/// single source's link is `target`, and several make it a directory to go into. A taken name
/// asks `reporter`, as a copy does, and what an answer replaces is replaced in one step, by a
/// link made under a temporary name beside it; a directory there fails, and so does the source
/// itself, by device and inode, or where no inode tells, by its directory and its name, spelled
/// otherwise too. Other failures ask as well.
pub async fn link<V: Vfs>(
    vfs: &V,
    sources: Vec<V::Path>,
    target: V::Path,
    kind: LinkKind,
    reporter: &mut Reporter<V::Path>,
) -> Outcome {
    let mut job = Linker {
        vfs,
        kind,
        total: sources.len() as u64,
        reporter,
        rest: None,
        resolved: Vec::new(),
        aside: None,
        outcome: Outcome::default(),
    };
    if job.run(sources, target).await.is_err() {
        job.outcome.aborted = true;
    }
    job.outcome
}

/// Makes the symlink at `path` hold `text`, as stored: a new one, made under a temporary name
/// beside it, takes its place in one step, as [`rename`] gives it, so that the name never goes.
///
/// # Errors
///
/// [`VfsError::Changed`] if `path` is no symlink; what [`rename`] fails with, and what `vfs`
/// fails with as it looks at `path` and makes the new symlink.
pub async fn retarget<V: Vfs>(vfs: &V, path: &V::Path, text: &[u8]) -> Result<(), RenameError> {
    if vfs.symlink_metadata(path).await?.kind != FileKind::Symlink {
        return Err(VfsError::Changed(path.display()).into());
    }
    let (Some(dir), Some(name)) = (path.parent(), path.name()) else {
        return Err(VfsError::Io(io::ErrorKind::InvalidInput.into()).into());
    };
    let temporary = loop {
        let temporary = dir.join_name(&temporary_name(name));
        match vfs.create_symlink(text, &temporary).await {
            Ok(()) => break temporary,
            Err(VfsError::AlreadyExists(..)) => {}
            Err(error) => return Err(error.into()),
        }
    };
    let renamed = rename(vfs, &temporary, path, true).await;
    if renamed.is_err() {
        discard(vfs, &temporary).await;
    }
    renamed
}

struct Linker<'a, V: Vfs> {
    vfs: &'a V,
    kind: LinkKind,
    total: u64,
    reporter: &'a mut Reporter<V::Path>,
    rest: Option<Same<V::Path>>,
    /// Directories resolved for relative symlinks, each with where it leads.
    resolved: Vec<(V::Path, V::Path)>,
    /// What a rename put aside to make way and could not put back, and its name.
    aside: Option<(V::Path, V::Path)>,
    outcome: Outcome,
}

impl<V: Vfs> Linker<'_, V> {
    async fn run(&mut self, sources: Vec<V::Path>, target: V::Path) -> Result<(), Aborted> {
        let Some(into) = self.place(&target, sources.len()).await? else {
            self.outcome.skipped += self.total;
            return Ok(());
        };
        for source in sources {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let path = match (into, source.name()) {
                (true, Some(name)) => target.join_name(name),
                _ => target.clone(),
            };
            if self.link_one(&source, path).await? {
                self.outcome.done += 1;
            } else {
                self.outcome.skipped += 1;
            }
        }
        Ok(())
    }

    /// Whether the links go into `target`, a directory, which several sources make if it is
    /// not there; `None` if a failure to tell or to make it was skipped.
    async fn place(&mut self, target: &V::Path, count: usize) -> Result<Option<bool>, Aborted> {
        loop {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let (step, error) = match self.vfs.metadata(target).await {
                Ok(metadata) if metadata.kind == FileKind::Dir => return Ok(Some(true)),
                Ok(_) | Err(VfsError::NotFound(..)) if count == 1 => return Ok(Some(false)),
                Ok(_) | Err(VfsError::NotFound(..)) => match self.vfs.create_dir(target).await {
                    Ok(()) => return Ok(Some(true)),
                    Err(error) => (Step::Create, error),
                },
                Err(error) => (Step::Inspect, error),
            };
            match self.reporter.ask(target.clone(), step, error).await {
                Decision::Retry => {}
                Decision::Skip => return Ok(None),
                Decision::Abort => return Err(Aborted),
            }
        }
    }

    /// Links `source` at `path`, asking about failures; whether it made the link rather than
    /// leave it.
    async fn link_one(&mut self, source: &V::Path, mut path: V::Path) -> Result<bool, Aborted> {
        loop {
            let (at, step, error) = match self.try_link(source, &mut path).await {
                Ok(made) => return Ok(made),
                Err(Stop::Aborted) => return Err(Aborted),
                Err(Stop::Failed(at, step, error)) => (at, step, error),
            };
            let decision = self.reporter.ask(at, step, error).await;
            put_back(self.vfs, &mut self.aside).await;
            match decision {
                Decision::Retry => {}
                Decision::Skip => return Ok(false),
                Decision::Abort => return Err(Aborted),
            }
        }
    }

    /// Makes the link to `source` at `path`, or at the name an answer gives instead; whether it
    /// made it, rather than leave the name as it is.
    async fn try_link(
        &mut self,
        source: &V::Path,
        path: &mut V::Path,
    ) -> Result<bool, Stop<V::Path>> {
        let vfs = self.vfs;
        let metadata = (vfs.symlink_metadata(source).await)
            .map_err(|error| failed(source, Step::Inspect, error))?;
        loop {
            let existing = match vfs.symlink_metadata(path).await {
                Ok(existing) => Some(existing),
                Err(VfsError::NotFound(..)) => None,
                Err(error) => return Err(failed(path, Step::Inspect, error)),
            };
            if let Some(existing) = &existing {
                // Before the first report of the job, so that one of a single entry goes back to
                // the dialog typed in.
                if *path == *source || existing.same_object(&metadata) {
                    return Err(failed(
                        path,
                        Step::Create,
                        VfsError::SameFile(path.display()),
                    ));
                }
                if existing.kind == FileKind::Dir {
                    let error = VfsError::AlreadyExists(path.display(), None);
                    return Err(failed(path, Step::Create, error));
                }
            }
            self.progress(source, path);
            let there = match existing {
                None => None,
                Some(existing) => match self.decide(source, &metadata, path, existing).await? {
                    Next::Replace(there) => Some(there),
                    Next::Skip => return Ok(false),
                    Next::To(other) => {
                        *path = other;
                        continue;
                    }
                },
            };
            let text = self.text(source, path).await?;
            if let Some(there) = there {
                self.replace((source, &metadata), &there, text.as_deref(), path)
                    .await?;
                return Ok(true);
            }
            match self.make(source, text.as_deref(), path).await {
                Ok(()) => return Ok(true),
                // Taken since it was looked at: what took it is asked about.
                Err(VfsError::AlreadyExists(..)) => {}
                Err(error) => return Err(failed(path, Step::Create, error)),
            }
        }
    }

    /// Reports the link to `source` at `path` as the one at hand: entries, with no bytes.
    fn progress(&self, source: &V::Path, path: &V::Path) {
        let Outcome { done, skipped, .. } = self.outcome;
        self.reporter.report(Event::Progress(Progress {
            current: source.clone(),
            target: Some(path.clone()),
            items_done: done + skipped,
            items_total: self.total,
            dirs: None,
            skipped,
            errors: self.reporter.errors(),
            bytes_done: 0,
            bytes_total: 0,
            bytes_copied: 0,
            file: None,
        }));
    }

    /// What to do about `existing`, the entry at `path` that the link to `source`, whose
    /// metadata is `metadata`, would replace: as an earlier answer for all says, or else as a
    /// question, whose answer it keeps for the rest if it says so.
    async fn decide(
        &mut self,
        source: &V::Path,
        metadata: &Metadata,
        path: &V::Path,
        existing: Metadata,
    ) -> Result<Next<V::Path>, Stop<V::Path>> {
        let name = path.name().unwrap_or_default();
        match &self.rest {
            Some(Same::Overwrite) => return Ok(Next::Replace(existing)),
            Some(Same::Skip) => return Ok(Next::Skip),
            Some(Same::Rename(dir)) => {
                return match free_name(self.vfs, dir, name).await {
                    Ok(free) => Ok(Next::To(free)),
                    Err(error) => Err(failed(path, Step::Inspect, error)),
                };
            }
            None => {}
        }
        let free = match path.parent() {
            Some(dir) => free_name(self.vfs, &dir, name).await.ok(),
            None => None,
        };
        let free = (free.as_ref().and_then(VfsPath::name))
            .map_or_else(|| numbered(name, 2), <[u8]>::to_vec);
        let (source, target) = (source.clone(), path.clone());
        let (source_metadata, target_metadata) = (metadata.clone(), existing.clone());
        let answer = self
            .reporter
            .question(|reply| Event::Exists {
                source,
                target,
                source_metadata,
                target_metadata,
                free,
                reply,
            })
            .await;
        let Conflict { this, rest } = answer.unwrap_or(Conflict::once(Choice::Abort));
        let renamed = match &this {
            Choice::Rename(bytes) => Some(V::Path::from_bytes(bytes)),
            _ => None,
        };
        // A link has no size or time of its own to weigh, so the question offers no more.
        if rest == Rest::Same {
            self.rest = match &this {
                Choice::Overwrite => Some(Same::Overwrite),
                Choice::Skip => Some(Same::Skip),
                Choice::Rename(_) => renamed.as_ref().and_then(VfsPath::parent).map(Same::Rename),
                Choice::Abort => None,
            };
        }
        match (this, renamed) {
            (Choice::Overwrite, _) => Ok(Next::Replace(existing)),
            (Choice::Skip, _) => Ok(Next::Skip),
            (Choice::Rename(_), Some(path)) => Ok(Next::To(path)),
            (Choice::Rename(_) | Choice::Abort, _) => Err(Stop::Aborted),
        }
    }

    /// What the symlink to `source` at `path` holds; `None` for a hard link.
    async fn text(
        &mut self,
        source: &V::Path,
        path: &V::Path,
    ) -> Result<Option<Vec<u8>>, Stop<V::Path>> {
        let (Some(from), Some(dir), Some(name), LinkKind::RelativeSymlink) =
            (path.parent(), source.parent(), source.name(), self.kind)
        else {
            return Ok((self.kind != LinkKind::HardLink).then(|| source.as_bytes().to_vec()));
        };
        let from = self.resolve(&from).await?;
        let to = self.resolve(&dir).await?.join_name(name);
        Ok(Some(relative(from.as_bytes(), to.as_bytes())))
    }

    /// Where the directory `dir` leads, the symlinks on the way resolved.
    // shortcut: a host whose realpath resolves no symlinks, as Go's pkg/sftp, gets a relative
    // symlink through one wrong; read the links on the way if such servers matter.
    async fn resolve(&mut self, dir: &V::Path) -> Result<V::Path, Stop<V::Path>> {
        if let Some((_, real)) = self.resolved.iter().find(|(known, _)| known == dir) {
            return Ok(real.clone());
        }
        let real = (self.vfs.canonicalize(dir).await)
            .map_err(|error| failed(dir, Step::Inspect, error))?;
        self.resolved.push((dir.clone(), real.clone()));
        Ok(real)
    }

    /// Makes the link to `source` at `path`: a symlink that holds `text`, or a hard link.
    async fn make(
        &self,
        source: &V::Path,
        text: Option<&[u8]>,
        path: &V::Path,
    ) -> Result<(), VfsError> {
        match text {
            Some(text) => self.vfs.create_symlink(text, path).await,
            None => self.vfs.hard_link(source, path).await,
        }
    }

    /// Makes the link to `source`, of `metadata`, under a temporary name beside `path`, and
    /// renames it over `there`, what is there, unless that is the source; what it replaces stays
    /// if anything fails.
    async fn replace(
        &mut self,
        (source, metadata): (&V::Path, &Metadata),
        there: &Metadata,
        text: Option<&[u8]>,
        path: &V::Path,
    ) -> Result<(), Stop<V::Path>> {
        let (Some(dir), Some(name)) = (path.parent(), path.name()) else {
            let error = VfsError::Io(io::ErrorKind::InvalidInput.into());
            return Err(failed(path, Step::Create, error));
        };
        let temporary = loop {
            let temporary = dir.join_name(&temporary_name(name));
            match self.make(source, text, &temporary).await {
                Ok(()) => break temporary,
                Err(VfsError::AlreadyExists(..)) => {}
                Err(error) => return Err(failed(path, Step::Create, error)),
            }
        };
        let result = match self
            .not_itself((source, metadata), there, &temporary, path)
            .await
        {
            Ok(()) => self.rename_over(&temporary, path).await,
            Err(stop) => Err(stop),
        };
        // A rename of a hard link over another name of its file does nothing, and leaves it.
        if result.is_err() || self.kind == LinkKind::HardLink {
            discard(self.vfs, &temporary).await;
        }
        result
    }

    /// Fails if `there`, at `path`, which `temporary`, made beside it, is to replace, is
    /// `source` itself, where no inode tells: `temporary` shows in the directory of `source`,
    /// and the name of `path` is that of `source` there, or it spelled otherwise.
    async fn not_itself(
        &self,
        (source, metadata): (&V::Path, &Metadata),
        there: &Metadata,
        temporary: &V::Path,
        path: &V::Path,
    ) -> Result<(), Stop<V::Path>> {
        if metadata.inode.is_some() && there.inode.is_some() {
            return Ok(());
        }
        let (Some(dir), Some(probe), Some(name)) = (source.parent(), temporary.name(), path.name())
        else {
            return Ok(());
        };
        let vfs = self.vfs;
        let inspect = |error| failed(source, Step::Inspect, error);
        match vfs.symlink_metadata(&dir.join_name(probe)).await {
            Ok(_) => {}
            Err(VfsError::NotFound(..)) => return Ok(()),
            Err(error) => return Err(inspect(error)),
        }
        let itself = source.name() == Some(name) || {
            let other = dir.join_name(name);
            match vfs.symlink_metadata(&other).await {
                Ok(there) => (spelled_otherwise(vfs, (source, metadata), (&other, &there)).await)
                    .map_err(inspect)?,
                Err(VfsError::NotFound(..)) => false,
                Err(error) => return Err(inspect(error)),
            }
        };
        if itself {
            return Err(failed(
                path,
                Step::Create,
                VfsError::SameFile(path.display()),
            ));
        }
        Ok(())
    }

    /// Gives `temporary` the name `path`, replacing what has it. Where the backend does not
    /// replace in one step, what has it goes aside and back if that fails; should it not go
    /// back, it does once the failure is answered.
    async fn rename_over(
        &mut self,
        temporary: &V::Path,
        path: &V::Path,
    ) -> Result<(), Stop<V::Path>> {
        let error = match rename(self.vfs, temporary, path, true).await {
            Ok(()) => return Ok(()),
            Err(RenameError::LeftAside(error, name)) => {
                if let Some(dir) = path.parent() {
                    self.aside = Some((dir.join_name(&name), path.clone()));
                }
                error
            }
            // A directory took the name since it was looked at.
            Err(RenameError::Exists(_)) => VfsError::AlreadyExists(path.display(), None),
            Err(RenameError::Vfs(error)) => error,
        };
        Err(failed(path, Step::Rename, error))
    }
}

fn failed<P: Clone>(path: &P, step: Step, error: VfsError) -> Stop<P> {
    Stop::Failed(path.clone(), step, error)
}

/// Removes `temporary`, a link made under a temporary name that is not to take a name, if it is
/// there; a failure goes to the log alone, as it would hide the one that left it.
async fn discard<V: Vfs>(vfs: &V, temporary: &V::Path) {
    match vfs.remove_file(temporary).await {
        Ok(()) | Err(VfsError::NotFound(..)) => {}
        Err(error) => tracing::warn!(
            path = %temporary.display(),
            ?error,
            "cannot remove a link made under a temporary name"
        ),
    }
}

/// The path from the directory `from` to `to`, both absolute and without `.` or `..`.
fn relative(from: &[u8], to: &[u8]) -> Vec<u8> {
    fn parts(path: &[u8]) -> Vec<&[u8]> {
        (path.split(|&byte| byte == b'/'))
            .filter(|part| !part.is_empty())
            .collect()
    }
    let (from, to) = (parts(from), parts(to));
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut path = vec![b"..".as_slice(); from.len() - common];
    path.extend(&to[common..]);
    if path.is_empty() {
        return b".".to_vec();
    }
    path.join(&b'/')
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, symlink};
    use std::path::{Path, PathBuf};

    use noc_vfs::{LocalFs, RemotePath};
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::job::Resolution;
    use crate::testing::{self, names};

    #[test]
    fn a_relative_path_climbs_to_what_the_two_share() {
        let relative = |from: &str, to: &str| {
            String::from_utf8(relative(from.as_bytes(), to.as_bytes())).unwrap()
        };
        assert_eq!(relative("/a/b", "/a/b/x"), "x");
        assert_eq!(relative("/a/b", "/a/c/x"), "../c/x");
        assert_eq!(relative("/a/b/c", "/x"), "../../../x");
        assert_eq!(relative("/", "/x/y"), "x/y");
        assert_eq!(
            relative("/a/", "/a//b"),
            "b",
            "empty parts count for nothing"
        );
        assert_eq!(relative("/a/bc", "/a/b/x"), "../b/x", "by whole names");
        assert_eq!(relative("/a", "/a"), ".");
    }

    /// What a job reported, besides how it ended: the failures, with their steps and whether
    /// they were the source itself, and the names asked about, with the free names offered.
    #[derive(Debug)]
    struct Seen<P> {
        failed: Vec<(P, Step, bool)>,
        exists: Vec<(P, Vec<u8>)>,
        totals: Vec<u64>,
    }

    /// Links `sources` at `target` with `vfs`, answering taken names with `conflicts` and
    /// failures with `answers`, each in turn.
    async fn run<V: Vfs>(
        vfs: &V,
        (sources, target): (Vec<V::Path>, V::Path),
        kind: LinkKind,
        conflicts: &[Conflict],
        answers: &[Resolution],
    ) -> (Outcome, Seen<V::Path>) {
        let (events, mut incoming) = mpsc::unbounded_channel();
        let mut reporter = Reporter::new(events, CancellationToken::new());
        let job = async {
            let outcome = link(vfs, sources, target, kind, &mut reporter).await;
            drop(reporter);
            outcome
        };
        let listen = async {
            let mut seen = Seen {
                failed: Vec::new(),
                exists: Vec::new(),
                totals: Vec::new(),
            };
            let (mut conflicts, mut answers) = (conflicts.iter(), answers.iter());
            while let Some(event) = incoming.recv().await {
                match event {
                    Event::Progress(progress) => seen.totals.push(progress.items_total),
                    Event::Failed {
                        path,
                        step,
                        error,
                        reply,
                    } => {
                        let itself = matches!(error, VfsError::SameFile(_));
                        seen.failed.push((path, step, itself));
                        let answer = *answers.next().expect("an answer for each failure");
                        let _ = reply.send(answer);
                    }
                    Event::Exists {
                        target,
                        free,
                        reply,
                        ..
                    } => {
                        seen.exists.push((target, free));
                        let conflict = conflicts.next().expect("an answer for each taken name");
                        let _ = reply.send(conflict.clone());
                    }
                    Event::Scanning { .. } | Event::Placed { .. } => {
                        panic!("a link job counts nothing and moves nothing");
                    }
                }
            }
            seen
        };
        tokio::join!(job, listen)
    }

    fn link_text(path: &Path) -> String {
        fs::read_link(path).unwrap().to_string_lossy().into_owned()
    }

    /// `src` holding `a` and `b`, `real/dst`, and `via`, a symlink to `real`.
    fn tree(root: &Path) -> impl Fn(&str) -> PathBuf {
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("real/dst")).unwrap();
        fs::write(root.join("src/a"), "a").unwrap();
        fs::write(root.join("src/b"), "b").unwrap();
        symlink("real", root.join("via")).unwrap();
        let root = root.to_path_buf();
        move |name| root.join(name)
    }

    #[tokio::test]
    async fn symlinks_go_into_a_directory_by_absolute_or_relative_paths() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        let sources = vec![path("src/a"), path("src/b")];
        let (outcome, seen) = run(
            &LocalFs,
            (sources.clone(), path("via/dst")),
            LinkKind::Symlink,
            &[],
            &[],
        )
        .await;
        assert_eq!(
            (outcome.done, outcome.skipped, outcome.aborted),
            (2, 0, false)
        );
        assert_eq!(seen.totals, [2, 2]);
        assert_eq!(names(&path("real/dst")), ["a", "b"]);
        assert_eq!(link_text(&path("real/dst/a")), path("src/a").display());

        // Through `via`, the link is two directories down from what they share.
        fs::create_dir(path("real/rel")).unwrap();
        let (outcome, _) = run(
            &LocalFs,
            (sources, path("via/rel")),
            LinkKind::RelativeSymlink,
            &[],
            &[],
        )
        .await;
        assert_eq!(outcome.done, 2);
        assert_eq!(link_text(&path("real/rel/a")), "../../src/a");
        assert_eq!(fs::read_to_string(path("real/rel/b")).unwrap(), "b");

        // One source to a name not there takes it; in its own directory, the name alone.
        let (outcome, _) = run(
            &LocalFs,
            (vec![path("src/a")], path("src/c")),
            LinkKind::RelativeSymlink,
            &[],
            &[],
        )
        .await;
        assert_eq!(outcome.done, 1);
        assert_eq!(link_text(&path("src/c")), "a");

        // Several to a name not there make it a directory.
        let sources = vec![path("src/a"), path("src/b")];
        run(
            &LocalFs,
            (sources, path("new")),
            LinkKind::Symlink,
            &[],
            &[],
        )
        .await;
        assert_eq!(names(&path("new")), ["a", "b"]);
    }

    #[tokio::test]
    async fn a_taken_name_asks_and_is_replaced_kept_or_left_for_another() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        fs::write(path("real/dst/a"), "old a").unwrap();
        fs::write(path("real/dst/b"), "old b").unwrap();
        let sources = || vec![path("src/a"), path("src/b")];
        let target = path("real/dst");

        let skip_all = Conflict {
            this: Choice::Skip,
            rest: Rest::Same,
        };
        let (outcome, seen) = run(
            &LocalFs,
            (sources(), target.clone()),
            LinkKind::Symlink,
            &[skip_all],
            &[],
        )
        .await;
        assert_eq!((outcome.done, outcome.skipped), (0, 2));
        assert_eq!(seen.exists.len(), 1, "once for all");
        assert_eq!(seen.exists[0].1, b"a_2");
        assert_eq!(fs::read_to_string(path("real/dst/a")).unwrap(), "old a");

        let overwrite = Conflict::once(Choice::Overwrite);
        let rename = Conflict::once(Choice::Rename(
            path("real/dst/b-link")
                .into_os_string()
                .into_encoded_bytes(),
        ));
        let (outcome, seen) = run(
            &LocalFs,
            (sources(), target),
            LinkKind::Symlink,
            &[overwrite, rename],
            &[],
        )
        .await;
        assert_eq!((outcome.done, outcome.skipped), (2, 0));
        assert_eq!(seen.exists.len(), 2);
        assert_eq!(
            names(&path("real/dst")),
            ["a", "b", "b-link"],
            "no name left over"
        );
        assert_eq!(link_text(&path("real/dst/a")), path("src/a").display());
        assert_eq!(fs::read_to_string(path("real/dst/b")).unwrap(), "old b");
        assert_eq!(fs::read_to_string(path("real/dst/b-link")).unwrap(), "b");
    }

    #[tokio::test]
    async fn a_link_never_takes_the_place_of_its_source() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        // The source by its own path, by another through a symlink, and by a hard link.
        fs::hard_link(path("src/b"), path("src/hard")).unwrap();
        symlink("src", path("alias")).unwrap();
        for target in ["src/a", "alias/a", "src/hard"] {
            let source = if target == "src/hard" {
                "src/b"
            } else {
                "src/a"
            };
            let skip = Resolution::once(Decision::Skip);
            let (outcome, seen) = run(
                &LocalFs,
                (vec![path(source)], path(target)),
                LinkKind::Symlink,
                &[],
                &[skip],
            )
            .await;
            assert_eq!(outcome.skipped, 1, "{target}");
            assert_eq!(
                seen.failed,
                [(path(target), Step::Create, true)],
                "{target}"
            );
            assert!(seen.totals.is_empty(), "before any report: {target}");
        }
        assert_eq!(fs::read_to_string(path("src/a")).unwrap(), "a");
        assert_eq!(names(&path("src")), ["a", "b", "hard"]);
    }

    #[tokio::test]
    async fn without_posix_rename_what_a_link_replaces_comes_back_once_its_failure_is_answered() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        fs::write(path("src/c"), "old c").unwrap();
        // What has the name goes aside; the rename of the link, and that back, then fail.
        let cut = io::ErrorKind::BrokenPipe;
        let vfs = testing::NoReplace::failing(&[vec![cut, cut]]);
        let overwrite = Conflict::once(Choice::Overwrite);
        let skip = Resolution::once(Decision::Skip);
        let (outcome, seen) = run(
            &vfs,
            (vec![path("src/a")], path("src/c")),
            LinkKind::Symlink,
            &[overwrite],
            &[skip],
        )
        .await;
        assert_eq!((outcome.done, outcome.skipped), (0, 1));
        assert_eq!(seen.failed, [(path("src/c"), Step::Rename, false)]);
        assert_eq!(
            names(&path("src")),
            ["a", "b", "c"],
            "back, and no name left over"
        );
        assert_eq!(fs::read_to_string(path("src/c")).unwrap(), "old c");

        // With nothing failing, it takes the place of what was there.
        let overwrite = Conflict::once(Choice::Overwrite);
        let (outcome, _) = run(
            &testing::NoReplace::default(),
            (vec![path("src/a")], path("src/c")),
            LinkKind::RelativeSymlink,
            &[overwrite],
            &[],
        )
        .await;
        assert_eq!(outcome.done, 1);
        assert_eq!(link_text(&path("src/c")), "a");
        assert_eq!(names(&path("src")), ["a", "b", "c"]);
    }

    #[tokio::test]
    async fn hard_links_are_the_file_under_another_name() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        fs::write(path("real/dst/a"), "old").unwrap();
        let sources = vec![path("src/a"), path("src"), path("src/b")];
        let overwrite = Conflict::once(Choice::Overwrite);
        let skip = Resolution::once(Decision::Skip);
        let (outcome, seen) = run(
            &LocalFs,
            (sources, path("real/dst")),
            LinkKind::HardLink,
            &[overwrite],
            &[skip],
        )
        .await;
        assert_eq!((outcome.done, outcome.skipped), (2, 1));
        assert_eq!(
            seen.failed,
            [(path("real/dst/src"), Step::Create, false)],
            "a directory"
        );
        let inode = |name: &str| fs::metadata(path(name)).unwrap().ino();
        assert_eq!(inode("real/dst/a"), inode("src/a"));
        assert_eq!(inode("real/dst/b"), inode("src/b"));
        assert_eq!(names(&path("real/dst")), ["a", "b"], "no name left over");
    }

    #[tokio::test]
    async fn a_symlink_takes_a_new_target_in_its_place() {
        let root = tempfile::tempdir().unwrap();
        let path = tree(root.path());
        symlink("a", path("src/link")).unwrap();
        retarget(&LocalFs, &path("src/link"), b"b").await.unwrap();
        assert_eq!(link_text(&path("src/link")), "b");
        assert_eq!(names(&path("src")), ["a", "b", "link"], "no name left over");
        let refused = retarget(&LocalFs, &path("src/a"), b"b").await;
        assert_matches!(refused, Err(RenameError::Vfs(VfsError::Changed(_))));
        assert_eq!(fs::read_to_string(path("src/a")).unwrap(), "a");

        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            return;
        };
        retarget(&sftp, &RemotePath::from("src/link"), b"../via")
            .await
            .unwrap();
        assert_eq!(link_text(&path("src/link")), "../via");
        assert_eq!(names(&path("src")), ["a", "b", "link"]);
    }

    #[tokio::test]
    async fn links_on_a_host() {
        let root = tempfile::tempdir().unwrap();
        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            return;
        };
        let path = tree(root.path());
        symlink("src", path("alias")).unwrap();
        let home = sftp.canonicalize(&RemotePath::from(".")).await.unwrap();
        let remote = |name: &str| home.join(name.as_bytes());

        let sources = vec![remote("src/a"), remote("src/b")];
        let (outcome, _) = run(
            &sftp,
            (sources.clone(), remote("via/dst")),
            LinkKind::RelativeSymlink,
            &[],
            &[],
        )
        .await;
        assert_eq!(outcome.done, 2);
        assert_eq!(link_text(&path("real/dst/a")), "../../src/a");

        let overwrite = Conflict::once(Choice::Overwrite);
        let (outcome, _) = run(
            &sftp,
            (vec![remote("src/a")], remote("real/dst/a")),
            LinkKind::HardLink,
            &[overwrite],
            &[],
        )
        .await;
        assert_eq!(outcome.done, 1);
        let inode = |name: &str| fs::symlink_metadata(path(name)).unwrap().ino();
        assert_eq!(inode("real/dst/a"), inode("src/a"));
        assert_eq!(names(&path("real/dst")), ["a", "b"]);

        // No inode tells that `alias/a` is the source: the link made beside it shows in `src`.
        let overwrite = Conflict::once(Choice::Overwrite);
        let skip = Resolution::once(Decision::Skip);
        let (outcome, seen) = run(
            &sftp,
            (vec![remote("src/a")], remote("alias/a")),
            LinkKind::Symlink,
            &[overwrite],
            &[skip],
        )
        .await;
        assert_eq!(outcome.skipped, 1);
        assert_eq!(seen.failed, [(remote("alias/a"), Step::Create, true)]);
        assert_eq!(fs::read_to_string(path("src/a")).unwrap(), "a");
        assert_eq!(names(&path("src")), ["a", "b"], "no name left over");
    }
}
