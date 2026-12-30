//! Сохранение перед выгрузкой через тот же пул, что и чтение этажей.
use super::{
    AssetLoadSubmitError, Assets, LdtkWorldEdits, LdtkWorldReader, LdtkWorldStream, LevelEdit,
    Texture, TextureHandle, WorldEditError, WorldEditLimits, WorldJob, WorldRequest,
    WorldStreamError, WorldStreamLimits,
};
use std::{
    error::Error,
    fmt,
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};
use yuyib_assets::{YPACK_FORMAT_VERSION, YPACK_MAGIC, YPackError, write_ypack};

const PRIMARY: &str = "world-edits.ypack";
const BACKUP: &str = "world-edits.backup.ypack";

type Result<T> = std::result::Result<T, AutosaveError>;
type Publication = std::result::Result<(), YPackError>;

/// Источник правок при открытии.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recovery {
    /// Обе копии отсутствовали.
    New,
    /// Прочитан основной файл.
    Primary,
    /// Основной файл цел, резервная копия отсутствует или устарела.
    PrimaryOnly,
    /// Прочитана резервная копия. Ближайшая выгрузка восстановит основной файл.
    Backup,
}

/// Ошибка открытия каталога, правки, фоновой записи или перехода.
#[derive(Debug)]
pub enum AutosaveError {
    /// Состояние меняется. Завершите опрос до следующей правки.
    Busy,
    /// Каталог уже занят другим потоком или процессом.
    Locked,
    /// Не удалось открыть хранилище.
    Io(io::Error),
    /// Ошибка команды или восстановления.
    Edits(WorldEditError),
    /// Ошибка потока этажей или очереди.
    Stream(WorldStreamError),
    /// Задача записи не вернула результат.
    Dropped,
    /// Не удалось опубликовать обе копии. Выгрузка отменена.
    Write(YPackError),
}

impl fmt::Display for AutosaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("LDtk transition in progress, poll until idle"),
            Self::Locked => f.write_str("LDtk autosave directory already in use"),
            Self::Io(e) => write!(f, "opening LDtk autosave: {e}"),
            Self::Edits(e) => e.fmt(f),
            Self::Stream(e) => e.fmt(f),
            Self::Dropped => f.write_str("LDtk autosave task dropped before confirmation"),
            Self::Write(e) => write!(f, "publishing LDtk autosave: {e}"),
        }
    }
}

impl Error for AutosaveError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Edits(e) => Some(e),
            Self::Stream(e) => Some(e),
            Self::Write(e) => Some(e),
            _ => None,
        }
    }
}

struct Slot {
    directory: PathBuf,
    _lock: File,
}

impl Slot {
    fn open(directory: &Path) -> Result<Self> {
        fs::create_dir_all(directory).map_err(AutosaveError::Io)?;
        let directory = directory.canonicalize().map_err(AutosaveError::Io)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("world-edits.lock"))
            .map_err(AutosaveError::Io)?;
        lock.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => AutosaveError::Locked,
            fs::TryLockError::Error(e) => AutosaveError::Io(e),
        })?;
        Ok(Self {
            directory,
            _lock: lock,
        })
    }

    fn file(&self, name: &str) -> Result<Option<File>> {
        let path = self.directory.join(name);
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(AutosaveError::Io(e)),
            Ok(meta) if !meta.is_file() => Err(AutosaveError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular LDtk autosave file",
            ))),
            Ok(_) => File::open(path).map(Some).map_err(AutosaveError::Io),
        }
    }

    fn mirrored(&self, bytes: &[u8]) -> Result<bool> {
        let Some(mut file) = self.file(BACKUP)? else {
            return Ok(false);
        };
        if file.metadata().map_err(AutosaveError::Io)?.len() != bytes.len() as u64 {
            return Ok(false);
        }
        let mut buffer = [0; 8192];
        for expected in bytes.chunks(buffer.len()) {
            let part = &mut buffer[..expected.len()];
            file.read_exact(part).map_err(AutosaveError::Io)?;
            if part != expected {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn publish(&self, snapshot: &LdtkWorldEdits) -> Publication {
        let entries = [snapshot.entry()];
        // A crash between renames leaves a complete, newer primary and
        // the last confirmed mirror. Never copy a damaged primary over it.
        for name in [PRIMARY, BACKUP] {
            write_ypack(self.directory.join(name), &entries)?;
            #[cfg(unix)]
            File::open(&self.directory)
                .and_then(|dir| dir.sync_all())
                .map_err(|source| YPackError::Io {
                    path: self.directory.clone(),
                    source,
                })?;
        }
        Ok(())
    }
}

impl<R: Read + Seek + Send + 'static> LdtkWorldReader<R> {
    fn recover(
        &mut self,
        slot: &Slot,
        limits: WorldEditLimits,
    ) -> Result<Option<(LdtkWorldEdits, Recovery)>> {
        let mut damaged = None;
        if let Some(file) = slot.file(PRIMARY)? {
            let bytes = Self::read_edit_bytes(file, limits).map_err(AutosaveError::Edits)?;
            if bytes.starts_with(YPACK_MAGIC)
                && bytes
                    .get(4..8)
                    .is_some_and(|version| version != YPACK_FORMAT_VERSION.to_le_bytes())
            {
                return Err(AutosaveError::Edits(WorldEditError::Invalid(
                    "unsupported autosave YPack version",
                )));
            }
            match Self::edit_record(&bytes) {
                Ok(record) => {
                    let edits = self
                        .restore_record(record, limits)
                        .map_err(AutosaveError::Edits)?;
                    let source = if slot.mirrored(&bytes)? {
                        Recovery::Primary
                    } else {
                        Recovery::PrimaryOnly
                    };
                    return Ok(Some((edits, source)));
                }
                Err(error) => damaged = Some(error),
            }
        }
        if let Some(file) = slot.file(BACKUP)? {
            let edits = self
                .read_edits(file, limits)
                .map_err(AutosaveError::Edits)?;
            return Ok(Some((edits, Recovery::Backup)));
        }
        match damaged {
            Some(error) => Err(AutosaveError::Edits(error)),
            None => Ok(None),
        }
    }

    /// Открывает поток и восстанавливает правки вне кадра. Выделите отдельный
    /// доверенный каталог для пары мир и профиль. Пути из пакета не используются.
    ///
    /// # Errors
    /// Занятый каталог, ошибка чтения, несовместимый мир, лимиты или ошибки привязки.
    pub fn into_autosave(
        mut self,
        textures: &Assets<Texture>,
        handles: &[TextureHandle],
        units_per_pixel: [f32; 2],
        limits: WorldStreamLimits,
        edit_limits: WorldEditLimits,
        directory: impl AsRef<Path>,
    ) -> Result<LdtkAutosave<R>> {
        let slot = Arc::new(Slot::open(directory.as_ref())?);
        let saved = self.recover(&slot, edit_limits)?;
        let stream = self
            .into_stream(textures, handles, units_per_pixel, limits)
            .map_err(AutosaveError::Stream)?;
        let (edits, recovery) = match saved {
            Some(pair) => pair,
            None => (
                stream.edits(edit_limits).map_err(AutosaveError::Edits)?,
                Recovery::New,
            ),
        };
        Ok(LdtkAutosave {
            stream,
            edits,
            slot,
            recovery,
            dirty: matches!(recovery, Recovery::Backup | Recovery::PrimaryOnly),
            writing: None,
        })
    }
}

/// Поток с сохранением правок перед удалением любого этажа из выбора.
/// Для выхода запросите `&[]` и доведите опрос до [`Self::is_idle`].
/// Уничтожение объекта не запускает запись и не ждёт уже переданную задачу.
pub struct LdtkAutosave<R> {
    stream: LdtkWorldStream<R>,
    edits: LdtkWorldEdits,
    slot: Arc<Slot>,
    recovery: Recovery,
    dirty: bool,
    writing: Option<Receiver<Publication>>,
}

impl<R: Read + Seek + Send + 'static> LdtkAutosave<R> {
    /// Доступ к выданным этажам, изображениям и статистике.
    #[must_use]
    pub fn stream(&self) -> &LdtkWorldStream<R> {
        &self.stream
    }

    /// Снимок правок, используемый при выборе этажей.
    #[must_use]
    pub fn edits(&self) -> &LdtkWorldEdits {
        &self.edits
    }

    /// Источник правок при открытии.
    #[must_use]
    pub fn recovery(&self) -> Recovery {
        self.recovery
    }

    /// Есть неподтверждённые правки или нужно восстановить одну из копий.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Нет текущих задач. До запроса выгрузки правки могут ещё оставаться в памяти.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.writing.is_none() && self.stream.is_idle()
    }

    /// Изменяет загруженный этаж. Повторный выбор обновляет видимую сетку.
    ///
    /// # Errors
    /// Переход не завершён, неверная команда или превышен лимит.
    pub fn apply_batch(&mut self, iid: &str, commands: &[LevelEdit]) -> Result<()> {
        if !self.is_idle() {
            return Err(AutosaveError::Busy);
        }
        self.dirty |= self
            .edits
            .update(&self.stream, iid, commands)
            .map_err(AutosaveError::Edits)?;
        Ok(())
    }

    /// Новый выбор заменяет ожидающий, включая период фоновой записи.
    ///
    /// # Errors
    /// Ошибка выбора или незавершённое чтение с неподтверждёнными правками.
    pub fn request(&mut self, iids: &[&str]) -> Result<WorldRequest> {
        if self.dirty && self.stream.flight.is_some() {
            return Err(AutosaveError::Busy);
        }
        self.stream
            .request_with_edits(iids, &self.edits)
            .map_err(AutosaveError::Edits)
    }

    /// Отменяет выбор. Начатая запись завершается независимо от отмены.
    pub fn cancel(&mut self) {
        self.stream.cancel();
    }

    /// Опрос из кадра. До подтверждения записи сохраняет старые этажи.
    /// За вызов передаёт в пул не более одной задачи без ожидания.
    ///
    /// # Errors
    /// При отказе очереди повторите опрос. При ошибке записи или потере задачи
    /// исправьте причину и повторите запрос. Правки остаются в памяти.
    pub fn poll(
        &mut self,
        textures: &Assets<Texture>,
        submit: impl FnOnce(WorldJob) -> std::result::Result<(), AssetLoadSubmitError>,
    ) -> Result<Option<WorldRequest>> {
        if let Some(rx) = &self.writing {
            let result = match rx.try_recv() {
                Ok(result) => result.map_err(AutosaveError::Write),
                Err(TryRecvError::Disconnected) => Err(AutosaveError::Dropped),
                Err(TryRecvError::Empty) => return Ok(None),
            };
            self.writing = None;
            if let Err(error) = result {
                self.stream.cancel();
                return Err(error);
            }
            self.dirty = false;
        }
        if self.dirty
            && self.stream.pending.as_ref().is_some_and(|next| {
                next.levels.is_empty()
                    || self
                        .stream
                        .front
                        .floors
                        .iter()
                        .any(|old| !next.levels.contains(&old.index))
            })
        {
            let (tx, rx) = mpsc::sync_channel(1);
            let slot = Arc::clone(&self.slot);
            let snapshot = self.edits.clone();
            submit(Box::new(move || {
                let result = slot.publish(&snapshot);
                drop(slot);
                let _ = tx.try_send(result);
            }))
            .map_err(|e| AutosaveError::Stream(WorldStreamError::Submit(e)))?;
            self.writing = Some(rx);
            return Ok(None);
        }
        self.stream
            .poll(textures, submit)
            .map_err(AutosaveError::Stream)
    }
}
