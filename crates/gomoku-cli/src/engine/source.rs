//! Where an engine's code comes from (Python's `resolve_source` and
//! `describe_rev`).
//!
//! Without `rev=` the engine is the running `gomoku` binary, the build of
//! the working tree. A `rev=` is exported once with `git archive` into
//! `<cache>/<sha>/src` and built with `cargo build --release` into a target
//! directory shared by all revisions, so dependencies compile once; the
//! binary is kept as `<cache>/<sha>/gomoku`. A `.complete` marker makes this
//! a one-time step per commit. `<cache>` is [`cache_root`], a per-user
//! directory, so no other user can plant a binary there. Delete it to clear
//! the cache.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::spec::EngineSpec;

/// Why an engine's program could not be found, built or described.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// `git` itself could not be started.
    #[error("git could not run: {0}")]
    GitNotRun(#[source] io::Error),
    /// `git` failed; its trimmed stderr.
    #[error("{0}")]
    Git(String),
    /// The running program's path is unknown.
    #[error("Engine {label}: cannot find this program: {source}")]
    CurrentExe {
        /// The engine's label.
        label: String,
        /// The error of `current_exe`.
        source: io::Error,
    },
    /// `rev=` outside a git repository.
    #[error("Engine {label}: rev= needs to be run inside the git repository")]
    NoRepository {
        /// The engine's label.
        label: String,
    },
    /// `rev=` names no commit.
    #[error("Unknown revision {rev}: {source}")]
    UnknownRevision {
        /// The revision as given.
        rev: String,
        /// git's error.
        source: Box<SourceError>,
    },
    /// `describe_rev` found no commit.
    #[error("Unknown revision: {0}")]
    UnknownCommit(#[source] Box<SourceError>),
    /// A file system step on the cache failed (`create`, `lock`, `clear`,
    /// `copy`).
    #[error("cannot {action} {}: {source}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// The file or directory.
        path: PathBuf,
        /// The error.
        source: io::Error,
    },
    /// `git archive` failed for a commit.
    #[error("cannot export {short}: {source}")]
    Export {
        /// The commit, shortened to 10 characters.
        short: String,
        /// git's error.
        source: Box<SourceError>,
    },
    /// A command (`tar`, `cargo`) could not be started.
    #[error("{context}: {source}")]
    CommandNotRun {
        /// The step, such as `cannot build 0123456789`.
        context: String,
        /// The error.
        source: io::Error,
    },
    /// A command failed; the last lines of its stderr.
    #[error("{context}:\n{tail}")]
    CommandFailed {
        /// The step, such as `cannot build 0123456789`.
        context: String,
        /// The last 15 lines of its stderr.
        tail: String,
    },
    /// The built revision predates `gomoku engine`.
    #[error("revision {short} has no engine worker (gomoku engine came with #44)")]
    NoEngineWorker {
        /// The commit, shortened to 10 characters.
        short: String,
    },
    /// The build could not be marked complete.
    #[error("cannot mark {short} built: {source}")]
    MarkBuilt {
        /// The commit, shortened to 10 characters.
        short: String,
        /// The error.
        source: io::Error,
    },
}

/// A [`SourceError::Io`] for `action` on `path`.
fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> SourceError {
    let path = path.to_path_buf();
    move |source| SourceError::Io {
        action,
        path,
        source,
    }
}

/// The cache of built revisions: `$XDG_CACHE_HOME/gomoku-match`, else
/// `$HOME/.cache/gomoku-match`, else `<temp>/gomoku-match` (Python uses
/// the shared temporary directory).
#[must_use]
pub fn cache_root() -> PathBuf {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("gomoku-match")
}

/// Run `git args` in `cwd` and return its trimmed stdout.
fn git(args: &[&str], cwd: &Path) -> Result<String, SourceError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .map_err(SourceError::GitNotRun)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(SourceError::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// The top of the git repository around the current directory, if any.
#[must_use]
pub fn find_repo() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    git(&["rev-parse", "--show-toplevel"], &cwd)
        .ok()
        .map(PathBuf::from)
}

/// The binary an engine runs: this one without `rev=`, else the cached
/// build of that revision (built on first use).
///
/// # Errors
///
/// `rev=` outside a git repository, an unknown revision, a failed export
/// or build, a revision without the `engine` subcommand, or a build lock
/// that cannot be taken.
pub fn resolve_program(spec: &EngineSpec, repo: Option<&Path>) -> Result<PathBuf, SourceError> {
    resolve_revision(spec.rev.as_deref(), &spec.label(), repo)
}

/// [`resolve_program`] for revision `rev` of an engine labelled `label`
/// (also the review oracle, which has no [`EngineSpec`]).
///
/// # Errors
///
/// As [`resolve_program`].
pub fn resolve_revision(
    rev: Option<&str>,
    label: &str,
    repo: Option<&Path>,
) -> Result<PathBuf, SourceError> {
    let Some(rev) = rev else {
        return std::env::current_exe().map_err(|source| SourceError::CurrentExe {
            label: label.to_owned(),
            source,
        });
    };
    let Some(repo) = repo else {
        return Err(SourceError::NoRepository {
            label: label.to_owned(),
        });
    };
    let sha = git(
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
        repo,
    )
    .map_err(|e| SourceError::UnknownRevision {
        rev: rev.to_owned(),
        source: Box::new(e),
    })?;
    build_revision(repo, &sha, &cache_root())
}

/// The binary of commit `sha`, built into `root` on first use.
fn build_revision(repo: &Path, sha: &str, root: &Path) -> Result<PathBuf, SourceError> {
    let dir = root.join(sha);
    let binary = dir.join(format!("gomoku{}", std::env::consts::EXE_SUFFIX));
    if dir.join(".complete").exists() {
        return Ok(binary);
    }
    fs::create_dir_all(root).map_err(io_error("create", root))?;
    // An advisory lock: a second build of the same commit waits here, and
    // the system releases it if this process dies mid-build, so a stale
    // lock file never blocks later builds.
    let lock = root.join(format!("{sha}.lock"));
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)
        .map_err(io_error("create", &lock))?;
    lock_file.lock().map_err(io_error("lock", &lock))?;
    if dir.join(".complete").exists() {
        return Ok(binary);
    }
    export_and_build(repo, sha, root, &dir, &binary).map(|()| binary)
}

fn export_and_build(
    repo: &Path,
    sha: &str,
    root: &Path,
    dir: &Path,
    binary: &Path,
) -> Result<(), SourceError> {
    let short = &sha[..sha.len().min(10)];
    let src = dir.join("src");
    if src.exists() {
        fs::remove_dir_all(&src).map_err(io_error("clear", &src))?;
    }
    fs::create_dir_all(&src).map_err(io_error("create", &src))?;
    let archive = dir.join("src.tar");
    git(
        &[
            "archive",
            "--format=tar",
            "-o",
            &archive.to_string_lossy(),
            sha,
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "crates",
        ],
        repo,
    )
    .map_err(|e| SourceError::Export {
        short: short.to_owned(),
        source: Box::new(e),
    })?;
    run(
        Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&src),
        &format!("cannot unpack {short}"),
    )?;
    let _ = fs::remove_file(&archive);
    let target = root.join("target");
    run(
        Command::new("cargo")
            .args(["build", "--release", "--locked", "-p", "gomoku-cli"])
            .arg("--target-dir")
            .arg(&target)
            .current_dir(&src)
            // The revision's rust-toolchain.toml decides, not the toolchain
            // of the cargo that runs this command.
            .env_remove("RUSTUP_TOOLCHAIN")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET_DIR"),
        &format!("cannot build {short}"),
    )?;
    let built = target
        .join("release")
        .join(format!("gomoku{}", std::env::consts::EXE_SUFFIX));
    fs::copy(&built, binary).map_err(io_error("copy", &built))?;
    let has_engine = Command::new(binary)
        .args(["engine", "--help"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !has_engine {
        return Err(SourceError::NoEngineWorker {
            short: short.to_owned(),
        });
    }
    fs::write(dir.join(".complete"), b"").map_err(|source| SourceError::MarkBuilt {
        short: short.to_owned(),
        source,
    })
}

/// Run `command`; on failure, `context` and the last lines of its stderr.
fn run(command: &mut Command, context: &str) -> Result<(), SourceError> {
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|source| SourceError::CommandNotRun {
            context: context.to_owned(),
            source,
        })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    let tail = lines[lines.len().saturating_sub(15)..].join("\n");
    Err(SourceError::CommandFailed {
        context: context.to_owned(),
        tail,
    })
}

/// One line naming the commit an engine runs, with a warning if its branch
/// is behind its upstream (Python's `describe_rev`).
///
/// # Errors
///
/// An unknown revision.
pub fn describe_rev(spec: &EngineSpec, repo: Option<&Path>) -> Result<String, SourceError> {
    let (Some(rev), Some(repo)) = (&spec.rev, repo) else {
        return Ok("working tree".to_owned());
    };
    let commit = format!("{rev}^{{commit}}");
    let line = git(&["log", "-1", "--format=%h %s", &commit], repo)
        .map_err(|e| SourceError::UnknownCommit(Box::new(e)))?;
    let Ok(upstream) = git(
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}@{{upstream}}"),
        ],
        repo,
    ) else {
        return Ok(line); // not a branch with an upstream
    };
    let behind = git(
        &["rev-list", "--count", &format!("{rev}..{upstream}")],
        repo,
    )?;
    if behind == "0" {
        Ok(line)
    } else {
        Ok(format!(
            "{line}  [WARNING: {rev} is {behind} commit(s) behind its upstream; fetch and update it]"
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn without_rev_the_engine_is_this_program() {
        let spec = EngineSpec::parse("minimax").unwrap();
        assert_eq!(
            resolve_program(&spec, None).unwrap(),
            std::env::current_exe().unwrap()
        );
        assert_eq!(
            describe_rev(&spec, find_repo().as_deref()).unwrap(),
            "working tree"
        );
    }

    #[test]
    fn a_rev_needs_a_repository_and_a_known_revision() {
        let spec = EngineSpec::parse("minimax,rev=main").unwrap();
        let err = resolve_program(&spec, None).unwrap_err().to_string();
        assert_eq!(
            err,
            "Engine minimax@main: rev= needs to be run inside the git repository"
        );
        if let Some(repo) = find_repo() {
            let spec = EngineSpec::parse("minimax,rev=no-such-revision-44").unwrap();
            let err = resolve_program(&spec, Some(&repo)).unwrap_err().to_string();
            assert!(
                err.starts_with("Unknown revision no-such-revision-44"),
                "{err}"
            );
            assert!(describe_rev(&spec, Some(&repo)).is_err());
            let head = EngineSpec::parse("minimax,rev=HEAD").unwrap();
            let line = describe_rev(&head, Some(&repo)).unwrap();
            let short = git(&["log", "-1", "--format=%h"], &repo).unwrap();
            assert!(line.starts_with(&short), "{line}");
        }
    }

    /// Builds `HEAD` twice in parallel into a fresh cache that holds a stale
    /// lock file, then once more
    /// from the cache, and starts the result as a worker. Needs the git
    /// history and cargo, and takes about 20 s cold: run with
    /// `cargo test -p gomoku-cli -- --ignored --nocapture rev_head`.
    #[test]
    #[ignore = "builds a revision with cargo (about 20 s)"]
    fn rev_head_builds_once_and_is_reused() {
        let repo = find_repo().expect("run inside the gomoku-rs repository");
        let sha = git(&["rev-parse", "HEAD"], &repo).unwrap();
        let root = std::env::temp_dir().join(format!("gomoku-match-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // A lock file left by an interrupted build must not block.
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(format!("{sha}.lock")), b"").unwrap();
        let started = Instant::now();
        let builds: Vec<_> = (0..2)
            .map(|_| {
                let (repo, sha, root) = (repo.clone(), sha.clone(), root.clone());
                thread::spawn(move || build_revision(&repo, &sha, &root))
            })
            .collect();
        let binaries: Vec<PathBuf> = builds
            .into_iter()
            .map(|b| b.join().unwrap().unwrap())
            .collect();
        let cold = started.elapsed();
        assert_eq!(binaries[0], binaries[1]);
        let started = Instant::now();
        assert_eq!(build_revision(&repo, &sha, &root).unwrap(), binaries[0]);
        let cached = started.elapsed();
        println!("cold build: {cold:.1?}, cached: {cached:.1?}");
        assert!(cached < Duration::from_secs(1));
        let mut engine = super::super::client::Engine::start(
            &EngineSpec::parse("minimax,depth=1").unwrap(),
            &binaries[0],
            15,
            Duration::from_secs(60),
        )
        .unwrap();
        assert!(engine.think(&[], false).is_ok());
        engine.close();
        let _ = fs::remove_dir_all(&root);
    }
}
