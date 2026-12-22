//! Named project recovery points. Each is an ordinary Sue stream followed
//! by a small checked note and a fixed footer. The note comes last so an
//! interrupted write never publishes a point. Listing reads only notes.
//! Only Sue's own UUID.suepoint files are eligible for rotation.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use sue_core::codec::{Reader, Writer, crc32};
use sue_core::{EntityId, SueFile};
use sue_platform::fs;
use sue_platform::time::UNIX_EPOCH;

use super::{Counting, WorkList};

const MAGIC: &[u8; 8] = b"SUE\0RCP1";
const FOOTER: u64 = 16;
const MAX_NOTE: u32 = 256 * 1024;
const EXT: &str = "suepoint";

/// The description of one complete point, with no document in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryPoint {
    /// The immutable name of the file in Sue's private folder.
    pub id: EntityId,
    pub(crate) name: String,
    pub(crate) source: String,
    // A saved path's exact encoded bytes, or an untitled document's stable
    // first entity. Two pictures called Untitled have separate limits.
    group: Vec<u8>,
    stamp: u64,
    size: u64,
}

impl RecoveryPoint {
    pub(crate) fn title(&self) -> &str {
        match self.group.first() {
            Some(b'P') => Path::new(&self.source)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&self.source),
            _ => &self.source,
        }
    }

    pub(crate) fn at(&self) -> u64 {
        self.stamp / 1_000_000_000
    }

    pub(crate) fn timestamp(&self) -> String {
        let seconds = self.at();
        let (year, month, day) = super::civil_date(seconds / 86_400);
        let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
    }

    /// A short label, never used as a path.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether this is a complete one-line label.
    #[must_use]
    pub fn valid_name(name: &str) -> bool {
        !name.trim().is_empty() && name.chars().count() <= 100 && !name.contains(char::is_control)
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut note = Writer::new();
        note.raw(&self.id.to_bytes());
        note.u64(self.stamp);
        note.u64(self.size);
        note.bytes(&self.group);
        note.str(&self.source);
        note.str(&self.name);
        let size = u32::try_from(note.as_bytes().len())
            .ok()
            .filter(|&n| n <= MAX_NOTE)
            .ok_or(io::ErrorKind::InvalidInput)?;
        note.u32(crc32(note.as_bytes()));
        note.u32(size);
        note.raw(MAGIC);
        Ok(note.into_bytes())
    }

    fn decode(id: EntityId, note: &[u8], size: u64) -> Option<Self> {
        let mut input = Reader::new(note);
        if input.raw(16).ok()? != id.to_bytes() {
            return None;
        }
        let stamp = input.u64().ok()?;
        if input.u64().ok()? != size {
            return None;
        }
        let group = input.bytes().ok()?.to_vec();
        let source = input.str().ok()?;
        let name = input.str().ok()?;
        (input.is_empty() && Self::valid_name(&name) && !group.is_empty()).then_some(Self {
            id,
            name,
            source,
            group,
            stamp,
            size,
        })
    }

    fn read(id: EntityId, file: &mut (impl Read + Seek)) -> io::Result<Self> {
        let damaged = || io::Error::from(io::ErrorKind::InvalidData);
        let len = file.seek(SeekFrom::End(0))?;
        let end = len.checked_sub(FOOTER).ok_or_else(damaged)?;
        file.seek(SeekFrom::Start(end))?;
        let mut footer = [0; FOOTER as usize];
        file.read_exact(&mut footer)?;
        let mut reader = Reader::new(&footer);
        let check = reader.u32().map_err(|_| damaged())?;
        let count = reader.u32().map_err(|_| damaged())?;
        if reader.rest() != MAGIC || count > MAX_NOTE {
            return Err(damaged());
        }
        let size = end.checked_sub(u64::from(count)).ok_or_else(damaged)?;
        file.seek(SeekFrom::Start(size))?;
        let mut note = vec![0; count as usize];
        file.read_exact(&mut note)?;
        if crc32(&note) != check {
            return Err(damaged());
        }
        Self::decode(id, &note, size).ok_or_else(damaged)
    }
}

/// A handle to the recovery folder, suitable for sending to a job.
#[derive(Clone, Debug)]
pub struct RecoveryPoints(PathBuf);

impl WorkList {
    /// Named points live independently of the journal Sue keeps by itself.
    #[must_use]
    pub fn recovery_points(&self) -> Option<RecoveryPoints> {
        self.dir().map(|dir| RecoveryPoints(dir.join("points")))
    }
}

impl RecoveryPoints {
    /// How many named points a project keeps at once.
    pub const KEEP: usize = 10;

    fn file(&self, id: EntityId) -> PathBuf {
        self.0.join(format!("{id}.{EXT}"))
    }

    /// Complete points newest first and the number of unreadable notes.
    ///
    /// # Errors
    /// If the folder exists but cannot be read.
    pub fn list(&self) -> io::Result<(Vec<RecoveryPoint>, usize)> {
        let entries = match fs::list_dir(&self.0, false) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut points = Vec::new();
        let mut unreadable = 0;
        for entry in entries {
            if entry.is_dir || entry.path.extension().is_none_or(|ext| ext != EXT) {
                continue;
            }
            let Some(id) = entry
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse().ok())
            else {
                continue;
            };
            if self.file(id) != entry.path {
                continue;
            }
            match fs::open(&entry.path).and_then(|mut file| RecoveryPoint::read(id, &mut file)) {
                Ok(point) => points.push(point),
                Err(_) => unreadable += 1,
            }
        }
        points.sort_unstable_by_key(|point| std::cmp::Reverse((point.stamp, point.id)));
        Ok((points, unreadable))
    }

    /// Streams a point into a fresh file. No existing point is touched.
    ///
    /// # Errors
    /// If the name is invalid or the write cannot be completed.
    pub fn create(
        &self,
        name: &str,
        project: Option<&Path>,
        untitled: (EntityId, &str),
        file: &SueFile,
    ) -> io::Result<RecoveryPoint> {
        if !RecoveryPoint::valid_name(name) || file.chunk(sue_core::file::ARENA).is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (source, group) = match project {
            Some(path) => (
                path.display().to_string(),
                [b"P".as_slice(), path.as_os_str().as_encoded_bytes()].concat(),
            ),
            None => (
                untitled.1.to_owned(),
                [b"U".as_slice(), &untitled.0.to_bytes()].concat(),
            ),
        };
        let elapsed = sue_core::clock::system_now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut stamp = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        // The page's clock can have coarse resolution. Never evict a
        // just-created point because its time tied an older one.
        if let Some(last) = self.list()?.0.iter().find(|p| p.group == group) {
            stamp = stamp.max(last.stamp.saturating_add(1));
        }
        let mut point = RecoveryPoint {
            id: EntityId::new(),
            name: name.trim().to_owned(),
            source,
            group,
            stamp,
            size: 0,
        };
        fs::create_dir_all(&self.0)?;
        fs::write_new_with(&self.file(point.id), |out| {
            file.write_to(&mut Counting {
                out,
                count: &mut point.size,
            })?;
            out.write_all(&point.encode()?)
        })?;
        Ok(point)
    }

    /// Removes older points for this project only after the new point is
    /// complete. Recheck ownership after listing. A simultaneous cleanup
    /// in another instance can have taken care of an old point already.
    ///
    /// # Errors
    /// If rotation failed. The newly created point remains available.
    pub fn rotate(&self, created: &RecoveryPoint) -> io::Result<()> {
        let (points, _) = self.list()?;
        if !points.contains(created) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        for old in points
            .iter()
            .filter(|p| p.group == created.group)
            .skip(Self::KEEP)
        {
            if old.id == created.id {
                continue;
            }
            let path = self.file(old.id);
            let read = fs::open(&path).and_then(|mut file| RecoveryPoint::read(old.id, &mut file));
            match read {
                Ok(current) if current == *old => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(e);
            }
        }
        Ok(())
    }

    /// Validates the selected point and writes a separate project. The
    /// caller chooses the new path. An occupied name is always refused.
    ///
    /// # Errors
    /// If the point is damaged, missing or cannot be written as a new file.
    pub fn copy_to(&self, id: EntityId, destination: &Path) -> Result<(), String> {
        let mut input = fs::open(self.file(id)).map_err(|e| e.to_string())?;
        let point = RecoveryPoint::read(id, &mut input).map_err(|e| e.to_string())?;
        input.rewind().map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        input
            .take(point.size)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != point.size {
            return Err(io::ErrorKind::UnexpectedEof.to_string());
        }
        let file = SueFile::from_bytes(&bytes).map_err(|e| e.to_string())?;
        drop(bytes);
        if file.chunk(sue_core::file::ARENA).is_none() {
            return Err(io::ErrorKind::InvalidData.to_string());
        }
        file.arena(&sue_model::registry())
            .map_err(|e| e.to_string())?;
        fs::write_new_with(destination, |mut out| file.write_to(&mut out))
            .map_err(|e| e.to_string())
    }
}
