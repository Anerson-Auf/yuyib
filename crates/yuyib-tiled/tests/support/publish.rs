use std::{fs, io::Write, path::Path};

pub fn publish(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{name}-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result.and_then(|()| fs::rename(&temp, dir.join(name))) {
        let _ = fs::remove_file(temp);
        return Err(error.into());
    }
    println!("{name} bytes={}", bytes.len());
    Ok(())
}
