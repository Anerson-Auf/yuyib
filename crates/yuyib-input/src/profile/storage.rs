use std::{
    collections::BTreeSet,
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
};

use super::{
    ActionId, INPUT_PROFILE_VERSION, InputControl, InputProfile, MAX_PROFILE_BYTES, ProfileError,
    VirtualStick2d,
};

const HEADER: &str = "yuyib.input ";

// FNV-1a detects accidental edits and torn writes. Files still need full validation.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

impl InputProfile {
    /// Canonical UTF-8 bytes ordered by stable control token, with LF endings.
    /// The binding and identifier limits keep every v1 encoding below 32 KiB.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bindings: Vec<_> = self
            .bindings
            .iter()
            .map(|(control, action)| (control.id().expect("validated control"), action))
            .collect();
        bindings.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut text = format!(
            "{HEADER}{INPUT_PROFILE_VERSION}\ndeadzone {}\n",
            self.stick.deadzone()
        );
        for (token, action) in bindings {
            writeln!(text, "{token} {}", action.as_str()).expect("writing to a string");
        }
        finish(text, self.bindings.len())
    }

    /// Decodes a complete profile using a host-owned catalog of allowed actions.
    /// Empty profiles explicitly remove all assignments.
    ///
    /// # Errors
    /// Rejects oversized or malformed files, unsupported versions, missing or
    /// extra records, duplicate sources, unknown actions and damaged payloads.
    pub fn from_bytes(bytes: &[u8], allowed: &BTreeSet<ActionId>) -> Result<Self, ProfileError> {
        let mut lines = records(bytes, HEADER, INPUT_PROFILE_VERSION)?;
        let raw = lines
            .next()
            .and_then(|line| line.strip_prefix("deadzone "))
            .ok_or(ProfileError::Malformed(2))?;
        if raw.len() > 64 {
            return Err(ProfileError::InvalidDeadzone);
        }
        let deadzone = raw
            .parse::<f32>()
            .map_err(|_| ProfileError::InvalidDeadzone)?;
        let stick = VirtualStick2d::new(deadzone).map_err(|_| ProfileError::InvalidDeadzone)?;
        let mut profile = Self {
            stick,
            ..Self::default()
        };
        let footer = lines.next_back().ok_or(ProfileError::Malformed(3))?;
        for (index, line) in lines.enumerate() {
            let number = index + 3;
            let (token, name) = line
                .split_once(' ')
                .ok_or(ProfileError::Malformed(number))?;
            let control =
                InputControl::from_id(token).ok_or(ProfileError::UnknownControl(number))?;
            profile.bind(control, name)?;
            let id = &profile.bindings[&control];
            if !allowed.contains(id) {
                return Err(ProfileError::UnknownAction(id.clone()));
            }
        }
        let count = profile.bindings.len();
        verify_footer(bytes, footer, count, count + 3)?;
        Ok(profile)
    }

    /// Reads one regular file from an application-selected path. No directory
    /// search, implicit defaults or fallback to a partially valid profile.
    ///
    /// # Errors
    /// Returns I/O or [`Self::from_bytes`] errors. Reads at most the byte
    /// budget plus one sentinel byte, even if a file grows after metadata.
    pub fn load(
        path: impl AsRef<Path>,
        allowed: &BTreeSet<ActionId>,
    ) -> Result<Self, ProfileError> {
        Self::from_bytes(&read_bytes(path.as_ref())?, allowed)
    }

    /// Writes and syncs a new sibling file, closes it, then renames it over
    /// the destination. Use an application-owned directory on a filesystem
    /// supporting same-directory replacement. No directories are created.
    ///
    /// # Errors
    /// Rejects an existing non-file target and reports I/O errors. The old
    /// destination is never opened for writing or deleted to retry a rename.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ProfileError> {
        write_bytes(path.as_ref(), &self.to_bytes())
    }
}

// Both input formats use a bounded UTF-8 envelope, explicit version and count.
// The payloads and the registries used to validate them stay independent.
pub(super) fn finish(mut text: String, count: usize) -> Vec<u8> {
    let hash = checksum(text.as_bytes());
    writeln!(text, "end {count} {hash:08x}").expect("writing to a string");
    debug_assert!(text.len() <= MAX_PROFILE_BYTES);
    text.into_bytes()
}

pub(super) fn records<'a>(
    bytes: &'a [u8],
    header: &str,
    expected: u32,
) -> Result<std::str::SplitTerminator<'a, char>, ProfileError> {
    if bytes.len() > MAX_PROFILE_BYTES {
        return Err(ProfileError::TooLarge);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|error| ProfileError::InvalidUtf8(error.valid_up_to()))?;
    let mut lines = text.split_terminator('\n');
    let version = lines
        .next()
        .and_then(|line| line.strip_prefix(header))
        .and_then(|s| s.parse::<u32>().ok().filter(|v| v.to_string() == s))
        .ok_or(ProfileError::Malformed(1))?;
    if version != expected {
        return Err(ProfileError::UnsupportedVersion(version));
    }
    Ok(lines)
}

pub(super) fn verify_footer(
    bytes: &[u8],
    footer: &str,
    entries: usize,
    footer_line: usize,
) -> Result<(), ProfileError> {
    let (count, hash) = footer
        .strip_prefix("end ")
        .and_then(|s| s.split_once(' '))
        .ok_or(ProfileError::Malformed(footer_line))?;
    if !bytes.ends_with(b"\n")
        || hash.len() != 8
        || !hash.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(ProfileError::Malformed(footer_line));
    }
    let payload = &bytes[..bytes.len() - footer.len() - 1];
    if count != entries.to_string() || u32::from_str_radix(hash, 16).ok() != Some(checksum(payload))
    {
        return Err(ProfileError::Integrity);
    }
    Ok(())
}

pub(super) fn read_bytes(path: &Path) -> Result<Vec<u8>, ProfileError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(ProfileError::NotRegularFile);
    }
    if metadata.len() > MAX_PROFILE_BYTES as u64 {
        return Err(ProfileError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path)?
        .take(MAX_PROFILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), ProfileError> {
    let name = path.file_name().ok_or(ProfileError::NotRegularFile)?;
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(ProfileError::NotRegularFile),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    for _ in 0..16 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut temp = name.to_os_string();
        temp.push(format!(".{}.{}.tmp", std::process::id(), id));
        let temp = path.with_file_name(temp);
        let mut file = match File::create_new(&temp) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };
        let write = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = write.and_then(|()| fs::rename(&temp, path)) {
            let _ = fs::remove_file(&temp);
            return Err(error.into());
        }
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free profile temporary name",
    )
    .into())
}
