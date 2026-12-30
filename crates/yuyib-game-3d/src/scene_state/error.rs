use std::{error::Error, fmt};

use crate::TransformHierarchyError;

/// Ресурс с отдельным пределом для снимка или проверки потомков.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneStateLimit3d {
    /// Размер снимка в байтах.
    Bytes,
    /// Число выбранных объектов.
    Objects,
    /// Число связей Parent3d вне выбранного набора.
    OtherParents,
    /// Число фильтров столкновений одного объекта.
    CollisionTags,
    /// Длина одного фильтра или имени слоя в байтах UTF-8.
    TagBytes,
}

impl SceneStateLimit3d {
    /// Верхняя граница включительно.
    #[must_use]
    pub const fn maximum(self) -> usize {
        match self {
            Self::Bytes => 16 * 1024 * 1024,
            Self::Objects => 65_536,
            Self::OtherParents => 131_072,
            Self::CollisionTags => 16,
            Self::TagBytes => 64,
        }
    }

    pub(super) fn check(self, actual: usize) -> Result<(), SceneStateError3d> {
        if actual > self.maximum() {
            Err(SceneStateError3d::Limit {
                resource: self,
                actual,
            })
        } else {
            Ok(())
        }
    }
}

/// Причина отказа до изменения компонентов. GUID имеют порядок байтов UUID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneStateError3d {
    /// Для сцены и объекта нужен ненулевой GUID.
    ZeroGuid,
    /// Превышен бюджет снимка или обхода зависимостей.
    Limit {
        /// Измеряемый ресурс.
        resource: SceneStateLimit3d,
        /// Полученное значение.
        actual: usize,
    },
    /// Список относится к другому World.
    WrongWorld,
    /// Идентификатор сцены в файле отличается от выбранной сцены.
    WrongScene {
        /// Идентификатор текущей сцены.
        expected: u128,
        /// Идентификатор в снимке.
        actual: u128,
    },
    /// Повтор идентификатора в файле или списке.
    DuplicateId(u128),
    /// Вторая привязка к той же сущности.
    DuplicateEntity {
        /// Ранее назначенный GUID.
        first: u128,
        /// Отклонённый GUID.
        second: u128,
    },
    /// В файле нет указанного объекта из списка.
    MissingObject(u128),
    /// В списке нет разрешения на объект из файла.
    UnknownObject(u128),
    /// Привязанная сущность больше не существует.
    StaleEntity(u128),
    /// Родитель объекта отсутствует в списке привязок.
    UnboundParent(u128),
    /// Отсутствующий родитель или несовместимый вид трансформации.
    InvalidParent {
        /// GUID потомка.
        child: u128,
        /// GUID указанного родителя.
        parent: u128,
    },
    /// Цикл связей, включая ссылку объекта на себя.
    Cycle(u128),
    /// Исходные данные не задают корректную трансформацию.
    InvalidTransform {
        /// GUID объекта.
        id: u128,
        /// Нарушенное условие.
        reason: &'static str,
    },
    /// Композиция трансформаций дала недопустимую матрицу.
    InvalidWorldTransform(u128),
    /// В снимке и в мире различается наличие Model3d.
    ModelMismatch(u128),
    /// Невозможно пересчитать зависимого потомка за пределами списка.
    Descendant(TransformHierarchyError),
    /// Неверная сигнатура снимка.
    InvalidMagic,
    /// Неподдерживаемая версия.
    UnsupportedVersion(u16),
    /// Недостаточно байтов для поля по указанному смещению.
    Truncated(usize),
    /// После последнего объекта остались лишние байты.
    TrailingBytes(usize),
    /// Неизвестный тип трансформации или противоречивые флаги объекта.
    InvalidRecord(u128),
    /// Имя слоя или фильтра не декодируется как UTF-8.
    InvalidTag(u128),
}

impl fmt::Display for SceneStateError3d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroGuid => f.write_str("scene and object GUIDs must be nonzero"),
            Self::Limit { resource, actual } => write!(
                f,
                "{resource:?} count {actual} exceeds {}",
                resource.maximum()
            ),
            Self::WrongWorld => f.write_str("bindings belong to another world"),
            Self::WrongScene { expected, actual } => {
                write!(f, "expected scene {expected:032x}, found {actual:032x}")
            }
            Self::DuplicateId(id) => write!(f, "duplicate object {id:032x}"),
            Self::DuplicateEntity { first, second } => {
                write!(f, "objects {first:032x} and {second:032x} share an entity")
            }
            Self::MissingObject(id) => write!(f, "missing saved object {id:032x}"),
            Self::UnknownObject(id) => write!(f, "object {id:032x} is outside the save set"),
            Self::StaleEntity(id) => write!(f, "object {id:032x} no longer exists"),
            Self::UnboundParent(id) => write!(f, "parent of {id:032x} is outside the save set"),
            Self::InvalidParent { child, parent } => {
                write!(f, "invalid parent {parent:032x} for {child:032x}")
            }
            Self::Cycle(id) => write!(f, "parent cycle at {id:032x}"),
            Self::InvalidTransform { id, reason } => {
                write!(f, "invalid transform of {id:032x} ({reason})")
            }
            Self::InvalidWorldTransform(id) => write!(f, "invalid world matrix of {id:032x}"),
            Self::ModelMismatch(id) => write!(f, "model presence mismatch for {id:032x}"),
            Self::Descendant(error) => write!(f, "invalid dependent transform ({error})"),
            Self::InvalidMagic => f.write_str("expected a Y3DS snapshot"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported scene state version {version}")
            }
            Self::Truncated(offset) => write!(f, "incomplete field at byte {offset}"),
            Self::TrailingBytes(count) => write!(f, "{count} unexpected trailing bytes"),
            Self::InvalidRecord(id) => write!(f, "invalid record for {id:032x}"),
            Self::InvalidTag(id) => write!(f, "invalid UTF-8 collision tag for {id:032x}"),
        }
    }
}

impl Error for SceneStateError3d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let Self::Descendant(error) = self {
            Some(error)
        } else {
            None
        }
    }
}
