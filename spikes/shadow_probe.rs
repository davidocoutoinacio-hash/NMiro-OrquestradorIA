use anyhow::{Context, Result, bail};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

fn git(cwd: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git").current_dir(cwd).args(args).output()?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn create_fixture(file_count: usize) -> Result<PathBuf> {
    let workspace = env::temp_dir().join(format!("orq-fixture-{}", std::process::id()));
    fs::create_dir_all(&workspace)?;
    for index in 0..file_count {
        let bucket = workspace.join(format!("dir-{:02}", index % 50));
        fs::create_dir_all(&bucket)?;
        fs::write(
            bucket.join(format!("file-{index:05}.txt")),
            format!("fixture {index}\n"),
        )?;
    }
    git(&workspace, &["init", "-b", "main"])?;
    git(&workspace, &["add", "-A"])?;
    git(
        &workspace,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@local",
            "commit",
            "-m",
            "fixture",
        ],
    )?;
    Ok(workspace)
}

fn snapshot(workspace: &Path, shadow: &Path, message: &str) -> Result<(String, u128)> {
    let started = Instant::now();
    let git_dir = shadow.to_str().unwrap();
    let work_tree = workspace.to_str().unwrap();
    git(
        workspace,
        &["--git-dir", git_dir, "--work-tree", work_tree, "add", "-A"],
    )?;
    git(
        workspace,
        &[
            "--git-dir",
            git_dir,
            "--work-tree",
            work_tree,
            "-c",
            "user.name=Orq",
            "-c",
            "user.email=orq@local",
            "commit",
            "--allow-empty",
            "-m",
            message,
        ],
    )?;
    let snapshot = git(workspace, &["--git-dir", git_dir, "rev-parse", "HEAD"])?;
    Ok((snapshot, started.elapsed().as_millis()))
}

fn main() -> Result<()> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let generated_fixture = matches!(arguments.as_slice(), [flag, _] if flag == "--fixture");
    let workspace = match arguments.as_slice() {
        [flag, count] if flag == "--fixture" => {
            create_fixture(count.parse().context("invalid fixture file count")?)?
        }
        [path] => PathBuf::from(path),
        _ => bail!("usage: shadow-probe <workspace> | --fixture <file-count>"),
    }
    .canonicalize()?;
    let user_git = workspace.join(".git");
    let head_before = user_git
        .exists()
        .then(|| git(&workspace, &["rev-parse", "HEAD"]))
        .transpose()?;
    let index_before = fs::metadata(user_git.join("index"))
        .and_then(|m| m.modified())
        .ok();

    let shadow = env::temp_dir().join(format!("orq-shadow-{}", std::process::id()));
    fs::create_dir_all(&shadow)?;
    git(&workspace, &["init", "--bare", shadow.to_str().unwrap()])?;
    let (baseline, baseline_ms) = snapshot(&workspace, &shadow, "orq baseline")?;
    if generated_fixture {
        fs::write(workspace.join("dir-00/file-00000.txt"), "fixture changed\n")?;
    }
    let (snapshot, incremental_ms) = snapshot(&workspace, &shadow, "orq incremental snapshot")?;

    let head_after = user_git
        .exists()
        .then(|| git(&workspace, &["rev-parse", "HEAD"]))
        .transpose()?;
    let index_after = fs::metadata(user_git.join("index"))
        .and_then(|m| m.modified())
        .ok();
    if head_before != head_after || index_before != index_after {
        bail!("shadow snapshot changed the user's HEAD or index")
    }
    println!(
        "baseline={baseline} baseline_ms={baseline_ms} snapshot={snapshot} incremental_ms={incremental_ms} user_repo_untouched=true workspace={} shadow={}",
        workspace.display(),
        shadow.display()
    );
    Ok(())
}
