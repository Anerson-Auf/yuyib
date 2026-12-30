//! Один снимок тайлов, спрайтов и теней для выбранной камеры и этажа.

use std::{error::Error, fmt};

use yuyib_ecs::prelude::{Entity, World};
use yuyib_render::{RenderFrame, RenderViewport};
use yuyib_render_2d::{
    LightRenderer2d, Lighting2d, LightingError2d, LightingSnapshot2d, LightingStats2d,
};

use super::{Game2dScene, Game2dSceneError, Game2dSceneStats, SceneSnapshot2d};
use crate::{TileCacheError2d, TileShadowLimits2d, TileShadowStats2d, cache::shadows};

/// Подготовленные спрайты и освещение без ссылок на ECS, камеру и GPU.
/// Можно извлечь несколько видов до записи первого прохода.
///
#[doc = include_str!("tile_shadows.md")]
pub struct LitSceneSnapshot2d {
    viewport: RenderViewport,
    scene: SceneSnapshot2d,
    lighting: Option<LightingSnapshot2d>,
    shadows: TileShadowStats2d,
}

impl LitSceneSnapshot2d {
    /// Спрайты и камера этого снимка.
    #[must_use]
    pub const fn scene(&self) -> &SceneSnapshot2d {
        &self.scene
    }

    /// Объём поиска в индексах карт.
    #[must_use]
    pub const fn shadows(&self) -> TileShadowStats2d {
        self.shadows
    }

    /// Оценка до записи команд. Для пустого прохода все счётчики нулевые.
    #[must_use]
    pub fn lighting_stats(&self) -> LightingStats2d {
        self.lighting
            .as_ref()
            .map(LightingSnapshot2d::stats)
            .unwrap_or_default()
    }
}

/// Счётчики одного успешно нарисованного вида.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LitSceneStats2d {
    /// Загрузка текстур и партии спрайтов.
    pub scene: Game2dSceneStats,
    /// Обход индексов карт при извлечении снимка.
    pub shadows: TileShadowStats2d,
    /// Дополнительный проход света.
    pub lighting: LightingStats2d,
}

/// Причина отказа до отрисовки освещённого вида.
#[derive(Debug)]
#[non_exhaustive]
pub enum LitSceneError2d {
    /// Ошибка обычной сцены, включая несовпадение области кадра.
    Scene(Game2dSceneError),
    /// Входные данные, совместимость или превышение бюджета теней и света.
    Lighting(LightingError2d),
    /// На видимой карте с маской столкновений в зоне света нет индекса.
    MissingCache(Entity),
    /// Ошибка индекса конкретной карты.
    Cache {
        /// Сущность карты или набора уровней.
        entity: Entity,
        /// Нарушенный лимит или неверные границы.
        error: TileCacheError2d,
    },
    /// Полный набор спрайтов пока нельзя нарисовать. Текстуры из очереди
    /// могут уже быть загружены и останутся доступными для повторной попытки.
    Incomplete {
        /// Команды без загруженной текстуры.
        missing: usize,
        /// Остаток списка за пределами бюджета партий.
        over_budget: usize,
    },
}

impl fmt::Display for LitSceneError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scene(error) => error.fmt(f),
            Self::Lighting(error) => error.fmt(f),
            Self::MissingCache(entity) => {
                write!(f, "tile shadows need TileQueryCache2d on {entity:?}")
            }
            Self::Cache { entity, error } => write!(f, "tile shadows on {entity:?}: {error}"),
            Self::Incomplete {
                missing,
                over_budget,
            } => write!(
                f,
                "incomplete lit scene, {missing} draws without textures, {over_budget} over budget"
            ),
        }
    }
}

impl Error for LitSceneError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Scene(error) => Some(error),
            Self::Lighting(error) => Some(error),
            Self::Cache { error, .. } => Some(error),
            Self::MissingCache(_) | Self::Incomplete { .. } => None,
        }
    }
}

impl Game2dScene {
    /// Задаёт бюджет поиска препятствий для следующих снимков.
    pub fn set_tile_shadow_limits(&mut self, limits: TileShadowLimits2d) {
        self.shadow_limits = limits;
    }

    /// Рисует мир, затем применяет свет. Интерфейс рисуйте после этого вызова.
    /// При отсутствии освещения по-прежнему достаточно [`Self::render`].
    /// Настройка, бюджеты и пример показаны в [`LitSceneSnapshot2d`].
    ///
    /// # Errors
    /// Возвращает ошибки [`Self::extract_lit_snapshot`] и [`Self::draw_lit_snapshot`].
    pub fn render_lit(
        &mut self,
        frame: &mut RenderFrame<'_>,
        world: &mut World,
        lighting: Lighting2d<'_>,
    ) -> Result<LitSceneStats2d, LitSceneError2d> {
        let snapshot = self.extract_lit_snapshot(world, frame.viewport(), lighting)?;
        self.draw_lit_snapshot(frame, &snapshot)
    }

    /// Добавляет к явным стенам освещения твёрдые клетки видимых карт и активных
    /// этажей в маске камеры. Координаты совпадают с коллизиями без параллакса.
    /// Клип освещения задаётся в абсолютных пикселях цели.
    ///
    /// # Errors
    /// Карта с маской столкновений в области запроса требует [`crate::TileQueryCache2d`].
    /// Неверные входные данные и превышение бюджета отвергают снимок целиком.
    pub fn extract_lit_snapshot(
        &self,
        world: &mut World,
        viewport: RenderViewport,
        lighting: Lighting2d<'_>,
    ) -> Result<LitSceneSnapshot2d, LitSceneError2d> {
        let camera = self.config.camera;
        let queries = lighting
            .shadow_queries(camera, viewport)
            .map_err(LitSceneError2d::Lighting)?;
        let mut walls = lighting.occluders.to_vec();
        let shadows = shadows::collect(
            world,
            self.mask,
            &queries,
            &mut walls,
            lighting.budget,
            self.shadow_limits,
        )?;
        let lighting = Lighting2d {
            occluders: &walls,
            ..lighting
        }
        .prepare(camera, viewport)
        .map_err(LitSceneError2d::Lighting)?;
        let scene = self
            .extract_snapshot(world, [viewport.width(), viewport.height()])
            .map_err(LitSceneError2d::Scene)?;
        Ok(LitSceneSnapshot2d {
            viewport,
            scene,
            lighting,
            shadows,
        })
    }

    /// Рисует ранее извлечённый вид без чтения карты и текущей камеры.
    ///
    /// # Errors
    /// Проверяет область кадра и доступность прохода до первой партии.
    /// При нехватке текстур или партий возвращает [`LitSceneError2d::Incomplete`]
    /// без частичной отрисовки мира.
    pub fn draw_lit_snapshot(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: &LitSceneSnapshot2d,
    ) -> Result<LitSceneStats2d, LitSceneError2d> {
        if snapshot.viewport != frame.viewport() {
            return Err(LitSceneError2d::Scene(
                Game2dSceneError::IncompatibleSnapshot,
            ));
        }
        if let Some(lighting) = &snapshot.lighting {
            self.light_renderer
                .get_or_insert_with(|| Box::new(LightRenderer2d::new_for_frame(frame)))
                .check_snapshot(frame, lighting)
                .map_err(LitSceneError2d::Lighting)?;
        }
        let scene = self
            .submit_snapshot(frame, &snapshot.scene, true)
            .map_err(LitSceneError2d::Scene)?;
        if scene.missing_texture_draws > 0 || scene.budget_limited_draws > 0 {
            return Err(LitSceneError2d::Incomplete {
                missing: scene.missing_texture_draws,
                over_budget: scene.budget_limited_draws,
            });
        }
        let lighting = match &snapshot.lighting {
            None => LightingStats2d::default(),
            Some(lighting) => self
                .light_renderer
                .as_mut()
                .ok_or(LitSceneError2d::Scene(
                    Game2dSceneError::InvalidInternalPolicy,
                ))?
                .draw_snapshot(frame, lighting)
                .map_err(LitSceneError2d::Lighting)?,
        };
        Ok(LitSceneStats2d {
            scene,
            lighting,
            shadows: snapshot.shadows,
        })
    }
}
