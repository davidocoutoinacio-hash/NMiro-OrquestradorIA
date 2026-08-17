use std::path::PathBuf;

/// Finds the product workspace when running through `tauri dev`, whose Rust
/// process may start in `src-tauri`. Packaged builds fall back to the process
/// working directory until the user selects an explicit agent workspace.
pub fn default_workspace() -> std::io::Result<PathBuf> {
    let current = std::env::current_dir()?;
    for candidate in current.ancestors() {
        if candidate.join("docs").join("ARCHITECTURE.md").is_file()
            && candidate.join("package.json").is_file()
        {
            return Ok(candidate.to_path_buf());
        }
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn development_workspace_contains_the_project_markers() {
        let workspace = default_workspace().unwrap();
        assert!(workspace.join("docs").join("ARCHITECTURE.md").is_file());
        assert!(workspace.join("package.json").is_file());
    }
}
