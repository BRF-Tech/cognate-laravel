//! translate-app with one expression nested far deeper than its own: `PostController@show`
//! answers `strtoupper()` of the post's title, here [`DEPTH`] times over. Both targets' tests
//! generate it on a stack far smaller than the translation needs.

use std::path::{Path, PathBuf};

pub const DEPTH: usize = 100;

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Writes the app under `dir`; `fixture`: translate-app's directory. Returns the app's.
pub fn write(fixture: &Path, dir: &Path) -> PathBuf {
    let app = dir.join("app");
    copy_tree(&fixture.join("app"), &app);
    let path = app.join("app/Http/Controllers/PostController.php");
    let source = std::fs::read_to_string(&path).unwrap();
    let call = "strtoupper($post->title)";
    assert_eq!(source.matches(call).count(), 1);
    let nested = format!(
        "{}$post->title{}",
        "strtoupper(".repeat(DEPTH),
        ")".repeat(DEPTH)
    );
    std::fs::write(&path, source.replace(call, &nested)).unwrap();
    app
}
