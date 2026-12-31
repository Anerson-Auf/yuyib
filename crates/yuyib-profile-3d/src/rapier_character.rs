//! Кинематический персонаж в существующем мире Rapier 3D.
//!
#![doc = include_str!("rapier_character/guide.md")]

use std::{error::Error, fmt};
use yuyib_character_3d::{CharacterController3d, CharacterControllerError3d};
use yuyib_physics::{BodyId3d, CollisionGroups3d, Vec3};

#[cfg(feature = "rapier")]
use yuyib_physics::queries3d::{Hit, ImpulseError, QueryError};
#[cfg(feature = "rapier")]
mod movement;
#[cfg(feature = "rapier")]
pub use movement::{
    RapierCcdTick3d, RapierCharacterStep3d, RapierContactConfig3d, RapierContactStep3d,
    RapierContinuousStep3d, RapierImpulseConfig3d, RapierImpulseStep3d,
};

#[cfg(all(test, feature = "rapier"))]
mod tests;

/// Параметры контактов. Скорость, радиус и уклон задаёт [`CharacterController3d`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RapierCharacterConfig3d {
    /// Полудлина цилиндра вдоль Y в метрах. Ноль выбирает шар.
    pub half_height: f32,
    /// Отступ от препятствия вдоль движения, больше нуля и меньше радиуса.
    pub skin: f32,
    /// Высота подъёма на ступеньку. Ноль отключает подъём на уступ.
    pub step_height: f32,
    /// Максимальное расстояние поиска опоры при спуске с поверхности.
    pub snap_distance: f32,
    /// Взаимная маска столкновений персонажа и геометрии мира.
    pub groups: CollisionGroups3d,
    /// Собственное тело персонажа, если оно уже представлено в мире.
    pub exclude: Option<BodyId3d>,
    /// Учитывать кинематические тела, сдвиг, вращение и наклон опоры.
    pub include_kinematics: bool,
    /// Бюджет запросов за тик, включая лучи на кромке и перенос.
    pub max_casts: u8,
}

impl Default for RapierCharacterConfig3d {
    fn default() -> Self {
        Self {
            half_height: 0.0,
            skin: 0.001,
            step_height: 0.26,
            snap_distance: 0.12,
            groups: CollisionGroups3d::all(),
            exclude: None,
            include_kinematics: true,
            max_casts: Self::MAX_CASTS,
        }
    }
}

impl RapierCharacterConfig3d {
    /// Жёсткая граница числа запросов за тик.
    pub const MAX_CASTS: u8 = 12;

    #[cfg(feature = "rapier")]
    fn validate(self, radius: f32) -> Result<(), RapierCharacterError3d> {
        use RapierCharacterError3d::InvalidConfig;
        for (field, value) in [
            ("half_height", self.half_height),
            ("step_height", self.step_height),
            ("snap_distance", self.snap_distance),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(InvalidConfig(field));
            }
        }
        if !(self.skin > 0.0 && self.skin < radius) {
            return Err(InvalidConfig("skin"));
        }
        if !(2.0 * (self.half_height + radius)).is_finite()
            || !(self.step_height + self.snap_distance + self.skin).is_finite()
        {
            return Err(InvalidConfig("bounds"));
        }
        if self.max_casts > Self::MAX_CASTS {
            return Err(InvalidConfig("max_casts"));
        }
        Ok(())
    }
}

/// Отказ не меняет контроллер, опору или её сохранённое положение.
#[derive(Debug)]
pub enum RapierCharacterError3d {
    /// Пакет собран без функции `rapier`.
    FeatureDisabled,
    /// Имя неверного параметра или `bounds` для переполнения габаритов.
    InvalidConfig(&'static str),
    /// Вектор движения либо положение не представимы в конечных координатах.
    InvalidMotion,
    /// Ошибка фиксированного шага или телепортации.
    Controller(Box<CharacterControllerError3d>),
    /// Достигнут указанный предел запросов за тик.
    CastLimit(u8),
    /// Ошибка самого запроса, включая ограничения индекса и точных проверок.
    #[cfg(feature = "rapier")]
    Query(QueryError),
    /// Форма уже пересекает препятствие глубже заданного отступа.
    #[cfg(feature = "rapier")]
    InitialPenetration(Hit),
    /// Перенос опорой перекрывает другое тело.
    #[cfg(feature = "rapier")]
    CarryBlocked(Hit),
    /// Ошибка расчёта или применения импульса в Rapier.
    #[cfg(feature = "rapier")]
    Impulse(ImpulseError),
    /// Необходимый импульс превышает допустимую величину в Н с.
    #[cfg(feature = "rapier")]
    ImpulseLimit {
        /// Требуемая величина.
        required: f32,
        /// Предел приложения.
        limit: f32,
    },
    /// Очередной контакт превышает предел числа подвижных тел за тик.
    #[cfg(feature = "rapier")]
    ContactLimit {
        /// Лимит приложения.
        limit: usize,
        /// Первое тело за пределом.
        next: Hit,
    },
    /// Реакция упирается в препятствие или одна из опор не допускает смещения.
    #[cfg(feature = "rapier")]
    ReactionBlocked(Hit),
}

impl fmt::Display for RapierCharacterError3d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FeatureDisabled => f.write_str("enable the rapier feature for yuyib-profile-3d"),
            Self::InvalidConfig(field) => write!(f, "invalid character contact setting {field}"),
            Self::InvalidMotion => f.write_str("character motion cannot be represented"),
            Self::Controller(e) => e.fmt(f),
            Self::CastLimit(limit) => write!(f, "character exceeded {limit} casts in a tick"),
            #[cfg(feature = "rapier")]
            Self::Query(e) => e.fmt(f),
            #[cfg(feature = "rapier")]
            Self::InitialPenetration(hit) => write!(
                f,
                "character overlaps {:?} by {} m",
                hit.body, hit.penetration
            ),
            #[cfg(feature = "rapier")]
            Self::CarryBlocked(hit) => write!(f, "blocked platform carry at {:?}", hit.body),
            #[cfg(feature = "rapier")]
            Self::Impulse(e) => e.fmt(f),
            #[cfg(feature = "rapier")]
            Self::ImpulseLimit { required, limit } => {
                write!(f, "contact requires {required} N s, limit {limit} N s")
            }
            #[cfg(feature = "rapier")]
            Self::ContactLimit { limit, next } => {
                write!(f, "contact limit {limit} exceeded by {:?}", next.body)
            }
            #[cfg(feature = "rapier")]
            Self::ReactionBlocked(hit) => write!(f, "blocked contact response at {:?}", hit.body),
        }
    }
}

impl Error for RapierCharacterError3d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Controller(e) => Some(e.as_ref()),
            #[cfg(feature = "rapier")]
            Self::Query(e) => Some(e),
            #[cfg(feature = "rapier")]
            Self::Impulse(e) => Some(e),
            _ => None,
        }
    }
}

impl From<CharacterControllerError3d> for RapierCharacterError3d {
    fn from(e: CharacterControllerError3d) -> Self {
        Self::Controller(Box::new(e))
    }
}

#[cfg(feature = "rapier")]
impl From<QueryError> for RapierCharacterError3d {
    fn from(e: QueryError) -> Self {
        Self::Query(e)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Support {
    body: BodyId3d,
    #[cfg(feature = "rapier")]
    pose: Option<yuyib_physics::queries3d::KinematicTransform>,
}

/// Владеет состоянием одного персонажа. Мир и порядок фиксированных тиков принадлежат приложению.
#[derive(Clone, Debug, PartialEq)]
pub struct RapierCharacter3d {
    controller: CharacterController3d,
    config: RapierCharacterConfig3d,
    support: Option<Support>,
}

impl RapierCharacter3d {
    /// Доступно ли движение по миру Rapier в этой сборке.
    #[must_use]
    pub const fn is_available() -> bool {
        cfg!(feature = "rapier")
    }

    /// Подключает существующий контроллер. Первая опора определяется на первом тике.
    ///
    /// # Errors
    ///
    /// [`RapierCharacterError3d::FeatureDisabled`] без `rapier`, иначе ошибка настроек формы.
    pub fn new(
        controller: CharacterController3d,
        config: RapierCharacterConfig3d,
    ) -> Result<Self, RapierCharacterError3d> {
        if !Self::is_available() {
            return Err(RapierCharacterError3d::FeatureDisabled);
        }
        #[cfg(feature = "rapier")]
        config.validate(controller.config().radius)?;
        Ok(Self {
            controller,
            config,
            support: None,
        })
    }

    /// Состояние для чтения между тиками.
    #[must_use]
    pub const fn controller(&self) -> &CharacterController3d {
        &self.controller
    }

    /// Возвращает контроллер с текущей позой и скоростью для другого способа движения.
    #[must_use]
    pub fn into_controller(self) -> CharacterController3d {
        self.controller
    }

    /// Действующие настройки проходов и фильтра.
    #[must_use]
    pub const fn config(&self) -> RapierCharacterConfig3d {
        self.config
    }

    /// Меняет только лимит запросов, сохраняя опору для повтора отклонённого тика.
    ///
    /// # Errors
    ///
    /// Отклоняет значения выше [`RapierCharacterConfig3d::MAX_CASTS`].
    #[cfg(feature = "rapier")]
    pub fn set_cast_limit(&mut self, max_casts: u8) -> Result<(), RapierCharacterError3d> {
        let next = RapierCharacterConfig3d {
            max_casts,
            ..self.config
        };
        next.validate(self.controller.config().radius)?;
        self.config = next;
        Ok(())
    }

    /// Тело под ногами после последнего успешного тика.
    #[must_use]
    pub fn support(&self) -> Option<BodyId3d> {
        self.support.map(|s| s.body)
    }

    /// Телепортирует центр нижней полусферы и сбрасывает скорость и привязку к опоре.
    ///
    /// # Errors
    ///
    /// Отклоняет нечисловое положение. Геометрия проверяется при следующем шаге.
    pub fn set_position(&mut self, position: Vec3) -> Result<(), RapierCharacterError3d> {
        self.controller.set_position(position)?;
        self.support = None;
        Ok(())
    }
}

#[cfg(all(test, not(feature = "rapier")))]
#[test]
fn disabled_is_explicit_and_mesh_controller_still_moves() {
    use yuyib_character_3d::CharacterInput3d;
    use yuyib_physics::TriangleMesh3d;
    let mut controller =
        CharacterController3d::new(Default::default(), Vec3::new(0., 1., 0.)).unwrap();
    assert!(!RapierCharacter3d::is_available());
    assert!(matches!(
        RapierCharacter3d::new(controller, Default::default()),
        Err(RapierCharacterError3d::FeatureDisabled)
    ));
    let mesh = TriangleMesh3d::from_indexed(
        &[
            Vec3::new(-4., 0., -4.),
            Vec3::new(0., 0., 4.),
            Vec3::new(4., 0., -4.),
        ],
        &[0, 1, 2],
    )
    .unwrap();
    for _ in 0..60 {
        controller
            .step_on_triangle_mesh(CharacterInput3d::idle(), &mesh)
            .unwrap();
    }
    assert!(controller.is_grounded() && controller.position().y < 1.);
}
