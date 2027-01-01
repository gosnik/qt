use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 1_048_576;
const MAX_CHARACTERS: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Character {
    pub name: String,
    pub model: String,
    pub voice: String,
    pub language: String,
    pub instructions: String,
}

fn validate(character: &Character) -> Result<(), String> {
    if character.name.trim().is_empty()
        || character.model.trim().is_empty()
        || character.name.len() > 256
        || character.model.len() > 512
        || character.voice.len() > 256
        || character.language.len() > 256
        || character.instructions.len() > 4096
    {
        return Err("Invalid voice character fields.".into());
    }
    Ok(())
}

fn directory(project: &Path, create: bool) -> Result<PathBuf, String> {
    let root = project.canonicalize().map_err(|e| e.to_string())?;
    let dir = root.join("sounds");
    if create {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            Err("The sounds directory must be a project directory.".into())
        }
        Ok(_) => Ok(dir),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(dir),
        Err(e) => Err(e.to_string()),
    }
}

fn read_cast(dir: &Path) -> Result<Vec<Character>, String> {
    let path = dir.join(".qt-voices.json");
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => {
            return Err("Voice cast must be a regular file.".into());
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Voice cast file is too large.".into());
    }
    let cast: Vec<Character> = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if cast.len() > MAX_CHARACTERS {
        return Err("Too many voice characters.".into());
    }
    for character in &cast {
        validate(character)?;
    }
    Ok(cast)
}

pub(super) fn load(project: &Path) -> Result<Vec<Character>, String> {
    read_cast(&directory(project, false)?)
}

pub(super) fn remember(project: &Path, character: Character) -> Result<Vec<Character>, String> {
    validate(&character)?;
    let dir = directory(project, true)?;
    let lock_path = dir.join(".qt-voices.lock");
    if let Ok(meta) = fs::symlink_metadata(&lock_path)
        && (!meta.is_file() || meta.file_type().is_symlink())
    {
        return Err("Voice cast lock must be a regular file.".into());
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut cast = read_cast(&dir)?;
    if let Some(existing) = cast.iter_mut().find(|c| c.name == character.name) {
        *existing = character;
    } else {
        if cast.len() >= MAX_CHARACTERS {
            return Err("Too many voice characters.".into());
        }
        cast.push(character);
    }
    let bytes = serde_json::to_vec_pretty(&cast).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Voice cast file is too large.".into());
    }
    let mut temporary = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    temporary.write_all(&bytes).map_err(|e| e.to_string())?;
    temporary.as_file().sync_all().map_err(|e| e.to_string())?;
    temporary
        .persist(dir.join(".qt-voices.json"))
        .map_err(|e| e.to_string())?;
    Ok(cast)
}
