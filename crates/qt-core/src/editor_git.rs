//! Read-only Git working-tree inspection for editor surfaces.
//!
//! [`working_tree_changes`] runs external processes synchronously, so callers
//! must invoke it from a worker/runtime task rather than the UI thread.

use std::{
    path::Path,
    process::{Command, Stdio},
    thread,
};

use anyhow::{Context as _, Result, anyhow, bail};

const MAX_PATCH_BYTES: usize = 64 * 1024;
const MAX_UNTRACKED_FILES: usize = 100;
const MAX_ERROR_BYTES: usize = 4 * 1024;

/// Return a bounded, displayable summary of the Git changes under `root`.
///
/// The result separates staged and unstaged patches and lists untracked paths
/// without reading their content. Git is always run at `root`, with external
/// diff drivers and text conversions disabled. This is deliberately a
/// synchronous API; UI callers must run it off the UI thread.
pub fn working_tree_changes(root: &Path) -> Result<String> {
    ensure_work_tree(root)?;

    let mut remaining_patch = MAX_PATCH_BYTES;
    let mut result = String::new();
    append_patch_section(
        &mut result,
        "Staged changes",
        root,
        &[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--patch",
            "--relative",
            "--",
            ".",
        ],
        &mut remaining_patch,
    )?;
    result.push_str("\n\n");
    append_patch_section(
        &mut result,
        "Unstaged changes",
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--patch",
            "--relative",
            "--",
            ".",
        ],
        &mut remaining_patch,
    )?;
    result.push_str("\n\n## Untracked files\n");

    let untracked = git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?;
    let mut count = 0;
    for path in untracked.stdout.split(|byte| *byte == 0) {
        if path.is_empty() {
            continue;
        }
        if count == MAX_UNTRACKED_FILES {
            result.push_str("- … additional untracked files omitted\n");
            break;
        }
        result.push_str("- `");
        result.push_str(&String::from_utf8_lossy(path).replace('`', "\\`"));
        result.push_str("`\n");
        count += 1;
    }
    if count == 0 {
        result.push_str("(none)\n");
    }

    Ok(result)
}

fn ensure_work_tree(root: &Path) -> Result<()> {
    let output = git(root, &["rev-parse", "--is-inside-work-tree"])
        .map_err(|error| anyhow!("{} is not a Git working tree: {error}", root.display()))?;
    if output.stdout.trim_ascii() == b"true" {
        Ok(())
    } else {
        bail!("{} is not a Git working tree", root.display());
    }
}

fn append_patch_section(
    result: &mut String,
    title: &str,
    root: &Path,
    args: &[&str],
    remaining: &mut usize,
) -> Result<()> {
    result.push_str("## ");
    result.push_str(title);
    result.push('\n');

    let output = git(root, args)?;
    if output.stdout.is_empty() {
        result.push_str("(none)\n");
        return Ok(());
    }

    let take = output.stdout.len().min(*remaining);
    result.push_str(&String::from_utf8_lossy(&output.stdout[..take]));
    *remaining -= take;
    if take < output.stdout.len() || output.stdout_truncated {
        if !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str("… patch output truncated\n");
    }
    Ok(())
}

struct GitOutput {
    stdout: Vec<u8>,
    stdout_truncated: bool,
}

fn git(root: &Path, args: &[&str]) -> Result<GitOutput> {
    let mut command = Command::new("git");
    command
        .args(["-c", "core.pager=cat", "-c", "diff.external=", "-C"])
        .arg(root)
        .arg("--no-pager")
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_PREFIX")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .with_context(|| format!("Failed to start Git for {}", root.display()))?;
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let stdout_reader = thread::spawn(move || read_limited(stdout, MAX_PATCH_BYTES));
    let stderr_reader = thread::spawn(move || read_limited(stderr, MAX_ERROR_BYTES));
    let status = child
        .wait()
        .with_context(|| format!("Failed while running Git for {}", root.display()))?;
    let (stdout, stdout_truncated) = stdout_reader
        .join()
        .map_err(|_| anyhow!("Failed to read Git output"))??;
    let (stderr, stderr_truncated) = stderr_reader
        .join()
        .map_err(|_| anyhow!("Failed to read Git error output"))??;

    if !status.success() {
        let mut detail = String::from_utf8_lossy(&stderr).trim().to_owned();
        if stderr_truncated {
            detail.push('…');
        }
        if detail.is_empty() {
            detail = format!("Git exited with {status}");
        }
        bail!("Git could not inspect {}: {detail}", root.display());
    }
    Ok(GitOutput {
        stdout,
        stdout_truncated,
    })
}

fn read_limited(mut reader: impl std::io::Read, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::with_capacity(limit.min(8192));
    let mut buffer = [0; 8192];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok((kept, truncated));
        }
        let remaining = limit.saturating_sub(kept.len());
        let take = read.min(remaining);
        kept.extend_from_slice(&buffer[..take]);
        truncated |= take < read;
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use tempfile::tempdir;

    use super::working_tree_changes;

    fn git(root: &std::path::Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn separates_staged_unstaged_and_untracked_changes() {
        let temp = tempdir().unwrap();
        git(temp.path(), &["init", "--quiet"]);
        std::fs::write(temp.path().join("tracked.txt"), "first\n").unwrap();
        git(temp.path(), &["add", "tracked.txt"]);
        std::fs::write(temp.path().join("tracked.txt"), "second\n").unwrap();
        std::fs::write(temp.path().join("untracked.txt"), "secret\n").unwrap();

        let changes = working_tree_changes(temp.path()).unwrap();
        assert!(changes.contains("## Staged changes"));
        assert!(changes.contains("+first"));
        assert!(changes.contains("## Unstaged changes"));
        assert!(changes.contains("+second"));
        assert!(changes.contains("## Untracked files\n- `untracked.txt`"));
        assert!(!changes.contains("secret"));
    }

    #[test]
    fn rejects_non_git_directories() {
        let temp = tempdir().unwrap();
        let error = working_tree_changes(temp.path()).unwrap_err();
        assert!(error.to_string().contains("not a Git working tree"));
    }

    #[test]
    fn limits_changes_to_the_requested_project_root() {
        let temp = tempdir().unwrap();
        git(temp.path(), &["init", "--quiet"]);
        let project = temp.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("inside.txt"), "inside\n").unwrap();
        std::fs::write(temp.path().join("outside.txt"), "outside\n").unwrap();
        git(temp.path(), &["add", "."]);

        let changes = working_tree_changes(&project).unwrap();
        assert!(changes.contains("inside.txt"));
        assert!(!changes.contains("outside.txt"));
    }
}
