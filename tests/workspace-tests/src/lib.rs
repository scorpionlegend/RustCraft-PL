//! Workspace-level boundary tests.
//!
//! These tests are intentionally not part of a published RCPL crate. They
//! enforce repository invariants that span multiple crates.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("workspace root")
    }

    fn collect_files(directory: &Path, extension: &str, output: &mut Vec<PathBuf>) {
        let entries = fs::read_dir(directory)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()));
        let mut paths: Vec<PathBuf> = entries
            .map(|entry| entry.expect("directory entry").path())
            .collect();
        paths.sort();
        for path in paths {
            let metadata = fs::symlink_metadata(&path).expect("path metadata");
            if metadata.is_dir() {
                collect_files(&path, extension, output);
            } else if metadata.is_file()
                && path
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value == extension)
            {
                output.push(path);
            }
        }
    }

    fn assert_no_rustcraft_reference(path: &Path, contents: &str) {
        if let Some((line_number, line)) = contents
            .lines()
            .enumerate()
            .find(|(_, line)| line.to_ascii_lowercase().contains("rustcraft"))
        {
            panic!(
                "{}:{} contains a RustCraft-specific reference; keep host metadata outside the RCPL core:\n{}",
                path.display(),
                line_number + 1,
                line
            );
        }
    }

    #[test]
    fn core_crates_have_no_rustcraft_specific_metadata() {
        let root = workspace_root();
        let crates_directory = root.join("crates");
        let mut crate_directories: Vec<PathBuf> = fs::read_dir(&crates_directory)
            .expect("crates directory")
            .map(|entry| entry.expect("crate entry").path())
            .filter(|path| path.is_dir())
            .collect();
        crate_directories.sort();
        assert!(!crate_directories.is_empty());

        for crate_directory in crate_directories {
            let manifest = crate_directory.join("Cargo.toml");
            let contents = fs::read_to_string(&manifest).expect("crate manifest");
            assert_no_rustcraft_reference(&manifest, &contents);

            let mut source_files = Vec::new();
            collect_files(&crate_directory.join("src"), "rs", &mut source_files);
            for source in source_files {
                let contents = fs::read_to_string(&source).expect("source file");
                assert_no_rustcraft_reference(&source, &contents);
            }
        }
    }
}
