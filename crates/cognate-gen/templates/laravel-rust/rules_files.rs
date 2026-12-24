
// Uploaded files --------------------------------------------------------------------------------

impl Valid {
    /// `$request->hasFile($key)`.
    pub fn has_file(&self, key: &str) -> bool {
        self.files.contains_key(key)
    }

    /// `$request->file($key)` to call a method of.
    pub fn file(&self, key: &str) -> laravel::Result<&UploadedFile> {
        crate::php::must_some(self.files.get(key), "store")
    }
}

/// The extension PHP gives a file by its content (`UploadedFile::extension()`), for the formats
/// whose first bytes settle it.
fn file_extension(file: &UploadedFile) -> laravel::Result<&'static str> {
    use std::io::Read;

    let mut head = Vec::new();
    std::fs::File::open(file.path())?.take(16).read_to_end(&mut head)?;
    let starts = |p: &[u8]| head.starts_with(p);
    if starts(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        Ok("png")
    } else if starts(b"\xFF\xD8\xFF") && !starts(b"\xFF\xD8\xFF\xF7") {
        Ok("jpg")
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Ok("gif")
    } else if head.len() >= 12 && starts(b"RIFF") && &head[8..12] == b"WEBP" {
        Ok("webp")
    } else if starts(b"%PDF-") {
        Ok("pdf")
    } else {
        Err(not_translated("the type of an uploaded file that isn't a PNG, JPEG, GIF, WebP or PDF"))
    }
}

/// `validateImage()`. PHP takes no file whose own name says it is PHP.
fn is_image(file: &UploadedFile) -> laravel::Result<bool> {
    let named = file.client_extension().unwrap_or_default().trim().to_ascii_lowercase();
    if ["php", "php3", "php4", "php5", "php7", "php8", "phtml", "phar"].contains(&named.as_str()) {
        return Ok(false);
    }
    Ok(file_extension(file)? != "pdf")
}

/// A local disk of config/filesystems.php.
pub struct Disk {
    /// Relative to the app's directory, or absolute.
    pub root: &'static str,
    /// Its `visibility`; `None` leaves a file's mode to the process.
    pub public: Option<bool>,
}

/// `$file->store($directory, $disk)`: the path on the disk, whose name is 40 random characters and
/// the extension of the content.
pub async fn store_file(file: &UploadedFile, directory: &str, disk: &Disk) -> laravel::Result<String> {
    let plain = |part: &str| !part.is_empty() && !part.starts_with('.') && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let directory = directory.strip_prefix('/').unwrap_or(directory);
    if !directory.is_empty() && !directory.split('/').all(plain) {
        return Err(not_translated("a directory whose name PHP's disk would normalize"));
    }
    let name = format!("{}.{}", laravel::str::random(40), file_extension(file)?);
    let path = if directory.is_empty() { name } else { format!("{directory}/{name}") };
    let root = laravel::config().app.base_path.join(disk.root);
    write_file(file.path(), &root.join(&path), disk.public)
        .map_err(|error| not_translated(format!("a file its disk refuses ({error}): PHP's store() gives false")))?;
    Ok(path)
}

/// Flysystem's `LocalFilesystemAdapter`: the modes of its `PortableVisibilityConverter`.
fn write_file(from: &std::path::Path, to: &std::path::Path, public: Option<bool>) -> std::io::Result<()> {
    let mut directories = std::fs::DirBuilder::new();
    directories.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut directories, if public == Some(true) { 0o755 } else { 0o700 });
    if let Some(parent) = to.parent() {
        directories.create(parent)?;
    }
    std::io::copy(&mut std::fs::File::open(from)?, &mut std::fs::File::create(to)?)?;
    #[cfg(unix)]
    if let Some(public) = public {
        let mode: std::fs::Permissions = std::os::unix::fs::PermissionsExt::from_mode(if public { 0o644 } else { 0o600 });
        std::fs::set_permissions(to, mode)?;
    }
    Ok(())
}
