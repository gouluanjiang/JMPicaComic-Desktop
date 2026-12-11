//! Files of ASMR downloads: the chosen ASMR folder, each task's staging under
//! `<root>/.asmr-staging/<task id>/`, and the no-replace move into
//! `<root>/<work folder>/<relative path>`. Network access lives elsewhere.
use crate::fs::{digest, Directory, EntryKind};
use crate::{error, Result};
use std::{
    collections::HashMap,
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::Path,
};
use workbench_storage::{asmr_component_is_safe, AsmrDownloadRoot};

pub const ASMR_STAGING: &str = ".asmr-staging";
const MAX_COMPONENT_CHARS: usize = 80;
const MAX_EXTENSION_CHARS: usize = 16;

/// Checks (and with `create`, makes) the folder and binds its identity.
/// Only the last component is ever created; its parent must exist.
pub fn asmr_prepare_root(path: &Path, create: bool) -> Result<AsmrDownloadRoot> {
    let text = path.to_str().ok_or(error("ASMR_ROOT_INVALID"))?;
    if !path.is_absolute() || text.chars().count() > 2048 {
        return Err(error("ASMR_ROOT_INVALID"));
    }
    if create && std::fs::symlink_metadata(path).is_err() {
        let parent = path.parent().ok_or(error("ASMR_ROOT_INVALID"))?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(error("ASMR_ROOT_INVALID"))?;
        Directory::open(parent)
            .map_err(|_| error("ASMR_ROOT_UNAVAILABLE"))?
            .create(name)
            .map_err(|_| error("ASMR_ROOT_UNAVAILABLE"))?;
    }
    let directory = Directory::open(path).map_err(|_| error("ASMR_ROOT_UNAVAILABLE"))?;
    Ok(AsmrDownloadRoot {
        path: text.to_owned(),
        file_key: directory.key()?,
    })
}

pub struct AsmrRoot {
    directory: Directory,
}

pub struct AsmrStaging {
    directory: Directory,
}

/// What a staging file holds when a run starts or resumes.
pub enum AsmrPart {
    /// Already complete: its SHA-256.
    Complete(String),
    /// Continue writing at the returned offset.
    Partial(File, u64),
}

#[derive(Debug, Eq, PartialEq)]
pub enum AsmrPromotion {
    Moved,
    /// An identical file was already in place; the staged copy is removed.
    AlreadyPresent,
}

fn part_name(file_id: u64) -> String {
    format!("f{file_id}.part")
}

fn final_name(file_id: u64) -> String {
    format!("f{file_id}")
}

fn task_name(task_id: &str) -> Result<&str> {
    if task_id.len() == 17
        && task_id.starts_with('a')
        && task_id[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        Ok(task_id)
    } else {
        Err(error("ASMR_TASK_INVALID"))
    }
}

/// Opens the bound folder; a different folder at the same path is refused.
pub fn asmr_open_root(root: &AsmrDownloadRoot) -> Result<AsmrRoot> {
    let directory =
        Directory::open(Path::new(&root.path)).map_err(|_| error("ASMR_ROOT_UNAVAILABLE"))?;
    if directory.key()? != root.file_key {
        return Err(error("ASMR_ROOT_CHANGED"));
    }
    Ok(AsmrRoot { directory })
}

fn open_or_create(parent: &Directory, name: &str) -> Result<(Directory, bool)> {
    match parent.probe(name)? {
        Some(EntryKind::Directory) => Ok((parent.child(name)?, false)),
        Some(_) => Err(error("ASMR_TARGET_BLOCKED")),
        None => Ok((parent.create(name)?, true)),
    }
}

fn existing(parent: &Directory, name: &str) -> Result<Option<Directory>> {
    match parent.probe(name)? {
        Some(EntryKind::Directory) => Ok(Some(parent.child(name)?)),
        Some(_) => Err(error("ASMR_TARGET_BLOCKED")),
        None => Ok(None),
    }
}

impl AsmrRoot {
    /// The task's staging folder, created on first use.
    pub fn staging(&self, task_id: &str) -> Result<AsmrStaging> {
        let (staging, created) = open_or_create(&self.directory, ASMR_STAGING)?;
        if created {
            // Best effort: a visible staging folder is still correct.
            let _ = self.directory.hide(ASMR_STAGING);
        }
        let (directory, _) = open_or_create(&staging, task_name(task_id)?)?;
        Ok(AsmrStaging { directory })
    }

    fn existing_staging(&self, task_id: &str) -> Result<Option<AsmrStaging>> {
        let Some(staging) = existing(&self.directory, ASMR_STAGING)? else {
            return Ok(None);
        };
        Ok(existing(&staging, task_name(task_id)?)?.map(|directory| AsmrStaging { directory }))
    }

    /// Moves a verified staging file into the work folder. Never replaces:
    /// an identical file already there counts as present, anything else stops.
    pub fn promote(
        &self,
        task_id: &str,
        folder: &str,
        relative_path: &str,
        file_id: u64,
        size: u64,
        sha256: &str,
    ) -> Result<AsmrPromotion> {
        let parts: Vec<&str> = relative_path.split('/').collect();
        if !asmr_component_is_safe(folder)
            || folder.starts_with('.')
            || !parts.iter().all(|part| asmr_component_is_safe(part))
        {
            return Err(error("ASMR_TARGET_INVALID"));
        }
        let (file_name, folders) = parts.split_last().ok_or(error("ASMR_TARGET_INVALID"))?;
        let (mut parent, _) = open_or_create(&self.directory, folder)?;
        for part in folders {
            parent = open_or_create(&parent, part)?.0;
        }
        let staging = self.existing_staging(task_id)?;
        let staged = match &staging {
            Some(staging) => staging.directory.probe(&final_name(file_id))?,
            None => None,
        };
        match parent.probe(file_name)? {
            None => {
                let staging = staging.ok_or(error("ASMR_STAGING_MISSING"))?;
                if staged != Some(EntryKind::File(size)) {
                    return Err(error("ASMR_STAGING_MISSING"));
                }
                staging
                    .directory
                    .move_no_replace(&final_name(file_id), &parent, file_name)
                    .map_err(|_| error("ASMR_TARGET_EXISTS"))?;
                Ok(AsmrPromotion::Moved)
            }
            Some(EntryKind::File(length)) if length == size => {
                let mut file = parent.read(file_name)?;
                if digest(&mut file)?.1 != sha256 {
                    return Err(error("ASMR_TARGET_EXISTS"));
                }
                drop(file);
                if let (Some(staging), Some(EntryKind::File(_))) = (&staging, staged) {
                    staging
                        .directory
                        .remove_exact_file(&final_name(file_id), size, sha256)?;
                }
                Ok(AsmrPromotion::AlreadyPresent)
            }
            Some(_) => Err(error("ASMR_TARGET_EXISTS")),
        }
    }

    /// Removes the task's staging folder if empty, then the shared one if
    /// empty. Anything else found there is left alone.
    pub fn finish(&self, task_id: &str) -> Result<()> {
        let Some(staging) = existing(&self.directory, ASMR_STAGING)? else {
            return Ok(());
        };
        if let Some(task) = existing(&staging, task_name(task_id)?)? {
            let empty = task.names()?.is_empty();
            drop(task);
            if empty {
                staging.remove_empty_child(task_id)?;
            }
        }
        if staging.names()?.is_empty() {
            drop(staging);
            self.directory.remove_empty_child(ASMR_STAGING)?;
        }
        Ok(())
    }

    /// Deletes an abandoned task's own staging files by their recorded names.
    pub fn cleanup(&self, task_id: &str, file_ids: &[u64]) -> Result<()> {
        if let Some(staging) = self.existing_staging(task_id)? {
            for file_id in file_ids {
                for name in [part_name(*file_id), final_name(*file_id)] {
                    if let Some(EntryKind::File(_)) = staging.directory.probe(&name)? {
                        staging.directory.remove_file(&name)?;
                    }
                }
            }
        }
        self.finish(task_id)
    }

    /// Whether each file is in place with its recorded size (cheap; no hash).
    pub fn present(&self, folder: &str, relative_path: &str, size: u64) -> Result<bool> {
        let Some(mut parent) = existing(&self.directory, folder)? else {
            return Ok(false);
        };
        let parts: Vec<&str> = relative_path.split('/').collect();
        let (file_name, folders) = parts.split_last().ok_or(error("ASMR_TARGET_INVALID"))?;
        for part in folders {
            match existing(&parent, part)? {
                Some(next) => parent = next,
                None => return Ok(false),
            }
        }
        Ok(parent.probe(file_name)? == Some(EntryKind::File(size)))
    }
}

impl AsmrStaging {
    /// Where the file stands in staging. A part longer than the file is
    /// discarded; a complete one is renamed and hashed.
    pub fn open(&self, file_id: u64, size: u64) -> Result<AsmrPart> {
        let done = final_name(file_id);
        if let Some(kind) = self.directory.probe(&done)? {
            if kind != EntryKind::File(size) {
                return Err(error("ASMR_STAGING_CHANGED"));
            }
            let mut file = self.directory.read(&done)?;
            return Ok(AsmrPart::Complete(digest(&mut file)?.1));
        }
        let part = part_name(file_id);
        match self.directory.probe(&part)? {
            None => Ok(AsmrPart::Partial(self.directory.create_file(&part)?, 0)),
            Some(EntryKind::File(length)) if length <= size => {
                let mut file = self.directory.resume_file(&part)?;
                file.seek(SeekFrom::Start(length))
                    .map_err(|_| error("DOWNLOAD_WRITE_FAILED"))?;
                if length == size {
                    drop(file);
                    return self.complete(file_id, size).map(AsmrPart::Complete);
                }
                Ok(AsmrPart::Partial(file, length))
            }
            Some(EntryKind::File(_)) => Ok(AsmrPart::Partial(self.restart(file_id)?, 0)),
            Some(_) => Err(error("ASMR_STAGING_CHANGED")),
        }
    }

    /// Empties the part file, for a host that ignored the requested range.
    pub fn restart(&self, file_id: u64) -> Result<File> {
        let file = self.directory.resume_file(&part_name(file_id))?;
        file.set_len(0)
            .map_err(|_| error("DOWNLOAD_WRITE_FAILED"))?;
        Ok(file)
    }

    /// Checks the length, hashes the part and renames it to its final name.
    pub fn complete(&self, file_id: u64, size: u64) -> Result<String> {
        let part = part_name(file_id);
        let mut file = self.directory.read(&part)?;
        let (length, sha256) = digest(&mut file)?;
        drop(file);
        if length != size {
            return Err(error("ASMR_SIZE_MISMATCH"));
        }
        self.directory
            .move_no_replace(&part, &self.directory, &final_name(file_id))
            .map_err(|_| error("ASMR_STAGING_CHANGED"))?;
        self.directory.sync()?;
        Ok(sha256)
    }
}

/// Appends bytes and makes them durable before the caller records progress.
pub fn asmr_write(file: &mut File, bytes: &[u8]) -> Result<()> {
    file.write_all(bytes)
        .map_err(|_| error("DOWNLOAD_WRITE_FAILED"))
}

pub fn asmr_flush(file: &mut File) -> Result<()> {
    file.sync_data().map_err(|_| error("DOWNLOAD_WRITE_FAILED"))
}

/// A Windows-safe name: forbidden characters become full-width look-alikes,
/// reserved device names get a leading underscore, and long names are cut
/// by characters while keeping a short extension.
pub fn asmr_safe_component(raw: &str) -> String {
    let mapped: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' => '＜',
            '>' => '＞',
            ':' => '：',
            '"' => '＂',
            '/' => '／',
            '\\' => '＼',
            '|' => '｜',
            '?' => '？',
            '*' => '＊',
            other => other,
        })
        .collect();
    let mut name = mapped.trim().trim_end_matches('.').trim_end().to_owned();
    if name.chars().count() > MAX_COMPONENT_CHARS {
        let extension = name
            .rfind('.')
            .map(|dot| &name[dot..])
            .filter(|ext| ext.chars().count() <= MAX_EXTENSION_CHARS && ext.len() > 1)
            .unwrap_or("")
            .to_owned();
        let keep = MAX_COMPONENT_CHARS - extension.chars().count();
        let stem: String = name[..name.len() - extension.len()]
            .chars()
            .take(keep)
            .collect();
        name = format!("{}{extension}", stem.trim_end().trim_end_matches('.'));
    }
    if name.is_empty() || name == "." || name == ".." {
        name = "_".into();
    }
    if !asmr_component_is_safe(&name) {
        name = format!("_{name}");
        if name.chars().count() > MAX_COMPONENT_CHARS {
            name = name.chars().take(MAX_COMPONENT_CHARS).collect();
        }
    }
    name
}

/// `RJ01234567 Title`, safe as a single folder name.
pub fn asmr_work_folder(code: &str, title: &str) -> String {
    let name = asmr_safe_component(&format!("{} {}", code.trim(), title.trim()));
    // A work folder never starts with a dot, so it can't meet the staging folder.
    name.strip_prefix('.')
        .map(|rest| format!("_{rest}"))
        .unwrap_or(name)
}

fn numbered(name: &str, number: usize) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    let suffix = format!(" ({number})");
    let keep =
        MAX_COMPONENT_CHARS.saturating_sub(suffix.chars().count() + extension.chars().count());
    let stem: String = stem.chars().take(keep).collect();
    format!("{}{suffix}{extension}", stem.trim_end())
}

/// Relative paths for files given as (folder names, file name) from the
/// site's tree. Names are made safe; names that then meet case-insensitively
/// within one folder get ` (2)`, ` (3)` and so on.
pub fn asmr_relative_paths(files: &[(Vec<String>, String)]) -> Vec<String> {
    // Lower-cased path -> (is a folder, the spelling first assigned).
    let mut taken: HashMap<String, (bool, String)> = HashMap::new();
    // Original folder path -> assigned path, so one source folder stays one.
    let mut folders: HashMap<Vec<String>, String> = HashMap::new();
    let mut result = Vec::with_capacity(files.len());
    let join = |parent: &str, name: String| {
        if parent.is_empty() {
            name
        } else {
            format!("{parent}/{name}")
        }
    };
    for (path, file) in files {
        let mut assigned = String::new();
        for depth in 0..path.len() {
            let key = path[..=depth].to_vec();
            if let Some(known) = folders.get(&key) {
                assigned = known.clone();
                continue;
            }
            let base = asmr_safe_component(&path[depth]);
            let mut number = 1;
            let next = loop {
                let name = if number == 1 {
                    base.clone()
                } else {
                    numbered(&base, number)
                };
                let candidate = join(&assigned, name);
                match taken.get(&candidate.to_lowercase()) {
                    // Source folders whose safe names meet share one folder.
                    Some((true, spelling)) => break spelling.clone(),
                    Some((false, _)) => number += 1,
                    None => {
                        taken.insert(candidate.to_lowercase(), (true, candidate.clone()));
                        break candidate;
                    }
                }
            };
            folders.insert(key, next.clone());
            assigned = next;
        }
        let base = asmr_safe_component(file);
        let mut number = 1;
        let path = loop {
            let name = if number == 1 {
                base.clone()
            } else {
                numbered(&base, number)
            };
            let candidate = join(&assigned, name);
            if taken.contains_key(&candidate.to_lowercase()) {
                number += 1;
                continue;
            }
            taken.insert(candidate.to_lowercase(), (false, candidate.clone()));
            break candidate;
        };
        result.push(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> (tempfile::TempDir, AsmrDownloadRoot) {
        let temp = tempfile::tempdir().unwrap();
        let path = std::fs::canonicalize(temp.path()).unwrap();
        #[cfg(windows)]
        let path = std::path::PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"));
        let root = asmr_prepare_root(&path.join("ASMR下载"), true).unwrap();
        (temp, root)
    }

    const TASK: &str = "a0123456789abcdef";

    fn stage(root: &AsmrRoot, file_id: u64, bytes: &[u8]) -> String {
        let staging = root.staging(TASK).unwrap();
        match staging.open(file_id, bytes.len() as u64).unwrap() {
            AsmrPart::Partial(mut file, offset) => {
                asmr_write(&mut file, &bytes[offset as usize..]).unwrap();
                asmr_flush(&mut file).unwrap();
                drop(file);
                staging.complete(file_id, bytes.len() as u64).unwrap()
            }
            AsmrPart::Complete(hash) => hash,
        }
    }

    #[test]
    fn staged_files_resume_verify_and_move_without_replacing() {
        let (_temp, bound) = root();
        let root = asmr_open_root(&bound).unwrap();
        let staging = root.staging(TASK).unwrap();
        // A first run stops after three bytes.
        let AsmrPart::Partial(mut file, 0) = staging.open(7, 6).unwrap() else {
            panic!("expected a new part");
        };
        asmr_write(&mut file, b"abc").unwrap();
        drop(file);
        // The next run continues at byte 3.
        let AsmrPart::Partial(mut file, 3) = staging.open(7, 6).unwrap() else {
            panic!("expected a resumed part");
        };
        asmr_write(&mut file, b"def").unwrap();
        drop(file);
        assert_eq!(
            staging.complete(7, 7).unwrap_err().code,
            "ASMR_SIZE_MISMATCH"
        );
        let hash = staging.complete(7, 6).unwrap();
        assert_eq!(
            root.promote(TASK, "RJ01 作品", "wav/01.wav", 7, 6, &hash)
                .unwrap(),
            AsmrPromotion::Moved
        );
        let target = Path::new(&bound.path)
            .join("RJ01 作品")
            .join("wav")
            .join("01.wav");
        assert_eq!(std::fs::read(&target).unwrap(), b"abcdef");
        // Repeating after a crash finds the identical file in place.
        assert_eq!(
            root.promote(TASK, "RJ01 作品", "wav/01.wav", 7, 6, &hash)
                .unwrap(),
            AsmrPromotion::AlreadyPresent
        );
        assert!(root.present("RJ01 作品", "wav/01.wav", 6).unwrap());
        // A different existing file is never replaced and staging is kept.
        let other = stage(&root, 8, b"ghijkl");
        assert_eq!(
            root.promote(TASK, "RJ01 作品", "wav/01.wav", 8, 6, &other)
                .unwrap_err()
                .code,
            "ASMR_TARGET_EXISTS"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"abcdef");
        root.finish(TASK).unwrap();
        assert!(
            Path::new(&bound.path)
                .join(ASMR_STAGING)
                .join(TASK)
                .join("f8")
                .exists(),
            "staging still holds file 8"
        );
        // Windows cannot remove a folder that still has an open handle.
        drop(staging);
        root.cleanup(TASK, &[8]).unwrap();
        assert!(!Path::new(&bound.path).join(ASMR_STAGING).exists());
    }

    #[test]
    fn an_identical_existing_file_counts_as_present() {
        let (_temp, bound) = root();
        let root = asmr_open_root(&bound).unwrap();
        let folder = Path::new(&bound.path).join("RJ02");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp3"), b"same").unwrap();
        let hash = stage(&root, 3, b"same");
        assert_eq!(
            root.promote(TASK, "RJ02", "a.mp3", 3, 4, &hash).unwrap(),
            AsmrPromotion::AlreadyPresent
        );
        root.finish(TASK).unwrap();
    }

    #[test]
    fn a_long_part_restarts_and_a_replaced_root_is_refused() {
        let (_temp, bound) = root();
        let root = asmr_open_root(&bound).unwrap();
        let staging = root.staging(TASK).unwrap();
        let AsmrPart::Partial(mut file, _) = staging.open(5, 2).unwrap() else {
            panic!()
        };
        asmr_write(&mut file, b"toolong").unwrap();
        drop(file);
        assert!(matches!(
            staging.open(5, 2).unwrap(),
            AsmrPart::Partial(_, 0)
        ));
        drop(staging);
        drop(root);
        let path = Path::new(&bound.path);
        let moved = path.with_file_name("old");
        std::fs::rename(path, &moved).unwrap();
        std::fs::create_dir(path).unwrap();
        assert_eq!(
            asmr_open_root(&bound).err().unwrap().code,
            "ASMR_ROOT_CHANGED"
        );
    }

    #[test]
    fn names_are_safe_unique_and_keep_their_extension() {
        assert_eq!(asmr_safe_component("a:b?.wav"), "a：b？.wav");
        assert_eq!(asmr_safe_component("CON.txt"), "_CON.txt");
        assert_eq!(asmr_safe_component(" trailing. "), "trailing");
        assert_eq!(asmr_safe_component(".."), "_");
        let long = format!("{}.flac", "长".repeat(200));
        let cut = asmr_safe_component(&long);
        assert_eq!(cut.chars().count(), MAX_COMPONENT_CHARS);
        assert!(cut.ends_with(".flac"));
        assert!(asmr_work_folder("RJ01", ".hidden").starts_with("RJ01"));
        assert_eq!(asmr_work_folder("", "..x"), "_.x");
        let paths = asmr_relative_paths(&[
            (vec!["wav".into()], "01.wav".into()),
            (vec!["WAV".into()], "01.wav".into()),
            (vec![], "a?.txt".into()),
            (vec![], "a？.txt".into()),
            (vec![], "wav".into()),
        ]);
        assert_eq!(
            paths,
            [
                "wav/01.wav",
                "wav/01 (2).wav",
                "a？.txt",
                "a？ (2).txt",
                "wav (2)"
            ]
        );
        for path in &paths {
            assert!(path.split('/').all(asmr_component_is_safe));
        }
    }
}
