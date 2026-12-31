use std::{error::Error, fmt};

use bevy_ecs::prelude::Entity;
use yuyib_physics::{DynamicsBackendError2d, TopDownMoveError2d};

use super::TopDownFrame2d;
use crate::Game2dProfileError;

/// Отказы запуска, ввода, движения и отрисовки профиля.
#[derive(Debug)]
#[non_exhaustive]
pub enum TopDownPlayableError2d {
    /// Сущность не существует или с неё удалена поза.
    MissingActor(Entity),
    /// В профиле уже есть живой цикл движения сверху.
    AlreadyBound,
    /// Цикл запущен в другом мире ECS.
    WrongProfile,
    /// Скорость отрицательна или неконечна.
    InvalidSpeed,
    /// Ошибка смещения, масштаба, сглаживания или упреждения камеры.
    InvalidCamera,
    /// Компонента внешней оси неконечна.
    InvalidAxis,
    /// Нарушен формат снимка или параметры актёра отличаются от сохранённых.
    InvalidCheckpoint(&'static str),
    /// Лимит вне допустимого диапазона.
    InvalidBudget {
        /// Поле параметров движения.
        setting: &'static str,
        /// Полученное значение.
        value: usize,
        /// Верхняя граница включительно. Нижняя равна единице.
        max: usize,
    },
    /// Недопустимая форма или начальные координаты.
    InvalidSpawn(TopDownMoveError2d),
    /// Перенос отклонён. Поза, группа, камера и накопленное время сохранены.
    Relocation(TopDownMoveError2d),
    /// Запрос движения отклонён до интеграции этого такта.
    Motion {
        /// Ошибка формы, контакта или бюджета.
        source: TopDownMoveError2d,
        /// Ранее завершённые такты этого кадра.
        completed: TopDownFrame2d,
    },
    /// Отказ при создании или продвижении мира.
    Dynamics(DynamicsBackendError2d),
    /// Ошибка отрисовки.
    Render(Game2dProfileError),
}

impl From<DynamicsBackendError2d> for TopDownPlayableError2d {
    fn from(error: DynamicsBackendError2d) -> Self {
        Self::Dynamics(error)
    }
}

impl fmt::Display for TopDownPlayableError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingActor(actor) => write!(f, "missing top-down actor or pose {actor:?}"),
            Self::AlreadyBound => f.write_str("profile already has a top-down loop"),
            Self::WrongProfile => f.write_str("top-down loop belongs to another profile"),
            Self::InvalidSpeed => f.write_str("speed must be finite and nonnegative"),
            Self::InvalidCamera => f.write_str("invalid top-down camera settings"),
            Self::InvalidAxis => f.write_str("move axis must be finite"),
            Self::InvalidCheckpoint(field) => write!(f, "invalid top-down checkpoint ({field})"),
            Self::InvalidBudget {
                setting,
                value,
                max,
            } => write!(f, "{setting} = {value} outside 1..={max}"),
            Self::InvalidSpawn(error) => write!(f, "invalid top-down spawn ({error})"),
            Self::Relocation(error) => write!(f, "top-down relocation failed ({error})"),
            Self::Motion { source, completed } => write!(
                f,
                "top-down motion failed after {} ticks ({source})",
                completed.ticks.len()
            ),
            Self::Dynamics(error) => error.fmt(f),
            Self::Render(error) => error.fmt(f),
        }
    }
}

impl Error for TopDownPlayableError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidSpawn(error)
            | Self::Relocation(error)
            | Self::Motion { source: error, .. } => Some(error),
            Self::Dynamics(error) => Some(error),
            Self::Render(error) => Some(error),
            _ => None,
        }
    }
}
