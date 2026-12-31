use std::{fs, io::Read, path::Path};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let read_error = |error| format!("cannot read {} ({error})", path.display());
    fs::File::open(path)
        .map_err(read_error)?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() > max {
        return Err(format!("{} exceeds {max} bytes", path.display()).into());
    }
    Ok(bytes)
}
